# Plan: fix/http-concurrency

Status: Stage 1 (timeouts, size limits, connection cap, regression tests),
Stage 2 (I/O-model ADR plus independent `oha`/`wrk` measurements) and Stage 3
(`RwLock<Vec<Route>>` instead of a mutex on the hot path) are done.
Stage 2 produced **ADR 0037** and the "Stage 2 — I/O model" section of
`benchmarks/http/report.md`; **ADR 0037 is accepted**. It keeps the epoll loop
on Linux, the capped thread-per-connection fallback elsewhere, and the bounded
thread-per-connection TLS path for v1.0. Over-cap plaintext connections receive
`503` with `Connection: close`; TLS connections are closed before the handshake.
TLS arrived afterwards and deliberately uses a thread-per-connection path rather
than the epoll loop, for the reasons and costs recorded in ADR 0034. The
checkboxes below are the original plan; Stage 2 is answered by ADR 0037 rather
than by ticking a box, and the Stage 1/3 boxes are left as the plan wrote them.

Branch: `fix/http-concurrency` (open after approval). No code changes until this plan is approved.

## Goals
Stop the outage (starvation, unbounded blocking, no limits), make concurrency model explicit (ADR + measurements), remove hot-path contention. No public performance/RAM claims until fixed and independently reproduced (wrk/oha). TLS decision memo must account for chosen I/O model.

## Stage 1 (small, safe, ship alone)
- [ ] **Read timeouts**: header-read timeout, body-read timeout, idle keep-alive timeout (env/configurable, sensible defaults). Close connections on timeout.
- [ ] **Size limits**: max request-line, header count/total bytes, body bytes. Return proper 400/431/413 with close or per-spec behavior.
- [x] **Connection cap**: global cap (configurable). When exceeded, plaintext paths return 503 with `Connection: close`; TLS paths close the socket without a plaintext 503 because the handshake has not run.
- [ ] **Regression tests** (deterministic worker count via `KODE_HTTP_WORKERS`): N workers, open N idle keep-alive conns → fresh request succeeds within bounded time (idle timeout or cap must release). Slowloris-style (headers one byte at a time). Timeouts/limits exercised.
- [ ] **Docs**: update behavior notes.

## Stage 2 (ADR + measurements, no commitment) — **done**, see ADR 0037
Compare on 1 vCPU / 1 GB server container, load gen in separate container:

| Option | I/O | Handler execution | Notes |
|---|---|---|---|
| 1 | Blocking thread-per-connection (small stacks), bounded by cap | Blocking OK if pooled | Simple; RSS grows with conns; need to cap. |
| 2a | Event loop (epoll/Linux, kqueue/macOS) + worker pool for handlers | Blocking handler won't stall I/O | Scalable; need to handle blocking handlers correctly. |
| 2b | 2a with vetted crate `mio` vs direct libc | same | Crate needs explicit approval + size impact. |

Measured (ADR 0037, `benchmarks/http/report.md`), with `oha` 1.16.0 and
`wrk` 4.2.0 replacing the in-repo client:
- RSS and peak RSS at 100, 1000, 10000 live idle keep-alive connections
- RPS, p50/p99/p99.9 at c=100, c=1000 (wrk or oha)
- CPU time per request (user+sys)
- Binary size delta
- LOC, Windows story (epoll/kqueue no Windows equiv; propose solution)

Recommendation recorded in ADR 0037 and accepted: keep the hand-written epoll
loop on Linux, keep the capped thread-per-connection fallback on macOS/Windows
and for TLS on every platform for v1.0, and do not add `mio` (measured at
+122,952 bytes in a `staticlib`, upper bound). The `503`-above-the-cap change
landed with its regression test. The TLS event loop is deferred until a measured
requirement exceeds the documented 1,024-connection contract.

## Stage 3 (contention)
- [ ] Replace global ROUTES lock on hot path with immutable snapshot (built at startup) or `RwLock`. Measure before/after.

## Cross-cutting requirements
- [ ] Handlers keep existing refcount/`THREADED` rules; leak-checked test with concurrent requests.
- [ ] Keep-alive, `Connection: close`, `Content-Length` compatible with current tests.
- [ ] Explain why `hey` misreported (check `Content-Length`/connection-close with `curl -v` and raw sockets). If server protocol bug → test + fix.
- [ ] Re-run full benchmark after each stage; keep before/after in `benchmarks/http/report.md`. PRELIMINARY banner until independently reproduced with `wrk` or `oha`.
- [ ] No public perf/RAM claims. 1.6MB RSS figure not valid (only handful live).
- [ ] TLS memo must state interaction with each I/O model (rustls works with blocking/non-blocking; needs per model).

## Testing strategy
- Deterministic: `KODE_HTTP_WORKERS=N` for all concurrency tests.
- Starvation regression: N workers + N idle keep-alive → new request succeeds within timeout.
- Slowloris: partial headers one byte at a time → timeout/400, doesn't block others.
- Overload: over cap → 503.
- Leak check under concurrency.

## Acceptance
All stages done, benchmarks reproduced with wrk/oha, ADR for model choice, before/after tables, no regressions in existing tests.
