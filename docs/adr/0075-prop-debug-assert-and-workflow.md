# ADR 0075: Seeded Property Testing (`std/prop`), `debug_assert`, and Developer Workflow Tooling

**Status:** Accepted  
**Date:** 2026-12-30

## Context

As Kode projects grow, developers and AI coding agents need fast feedback loops and reproducible failure diagnostics without adding language complexity, an embedded VM, or runtime overhead in release binaries:

1. **Sub-millisecond clean checks:** Hashing multi-megabyte source files on every warm `kode check` invocation takes ~180 ms on a 4M-line file even when nothing changed.
2. **Cache, profiling, and inspection tooling:** Developers need to inspect/prune the incremental cache (`kode cache`), profile compiler stages (`--self-profile`), rerun or inspect tests (`--failed`, `--last`, `--slowest`, `--list`), and inspect symbol callers or dead private definitions (`kode show`, `kode lint`).
3. **Property-based testing & shrinking:** Unit tests often miss edge cases; failing randomized tests need deterministic shrinking and compact replay tokens.
4. **Dev-only invariant checks & deterministic timing:** Functions need lightweight invariant checks stripped in `--release` (`debug_assert`), and task/sleep tests need a virtual-clock mode (`--deterministic-tasks`) to avoid wall-clock sleeps.

## Decision

1. **Stat-verified clean-check sidecar (`KODEICF 2`):** When `kode check` completes with zero errors and warnings, write a compact `.fast` sidecar recording compiler executable metadata, manifests, watched import paths, and `(len, mtime_sec, mtime_nsec)` for each file. On warm `kode check`, if `KODE_INCREMENTAL_STRICT_HASH` is unset and all files have sub-second mtime resolution (`nsec != 0`), verify stats directly without reading or hashing source files; otherwise fall back to the exact SHA-256 `CheckState` path.
2. **Workflow & inspection commands:**
   - `kode cache status|prune [--max-gb N] [--dry-run]` plus throttled auto-pruning (`KODE_CACHE_MAX_GB`, default 10 GiB -> 85%).
   - `--self-profile` stage timing on `check`, `build`, `run`, and `test`.
   - `kode test --failed`, `--last`, `--slowest N`, and call-graph-based `--list [fn]`.
   - `kode show <name> [path] [--callers]` and `kode lint [path] [--dead]`.
3. **Seeded property testing (`std/prop`):** Implement `Tape`, `new_tape`, `replay_tape`, `decode_token`, and `check(trials, prop)` in pure Kode (`std/prop.kode`), using a deterministic 31-bit Park-Miller LCG (overflow-safe in `i64`), choice-tape shrinking, and `kt1_...` replay tokens wired to `kode test --seed <N>` and `kode test --replay <token>`.
4. **`debug_assert` builtin:** Add `debug_assert(cond)` / `debug_assert(cond, msg)` in `kode-sema` and `kode-mir`, active in dev/test builds and stripped to a no-op when `--release` is passed for `build`/`run`.
5. **Deterministic virtual clock (`--deterministic-tasks`):** When `KODE_DETERMINISTIC_TASKS=1` is set (via `kode test --deterministic-tasks`), `kode_sleep(ms)` advances an atomic virtual nanosecond clock in `kode-rt` and yields instead of sleeping wall-clock time, and `kode_now_ns()` / `kode_now_ms()` read that virtual clock.

## Consequences

- Warm `kode check` on a 4M-line single file drops from ~182 ms to ~0.08–0.10 ms while remaining sound via `nsec != 0` and `KODE_INCREMENTAL_STRICT_HASH` fallbacks.
- `std/prop` requires zero new syntax, zero VM, and zero C/Rust runtime changes.
- `debug_assert` imposes zero runtime cost in `--release` binaries while keeping dev/test checks strict.
- `kode test --deterministic-tasks` keeps real threads for `Channel` safety while eliminating wall-clock `sleep` delays.

