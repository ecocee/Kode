# 0057 — Sendable channel payloads

Status: accepted
Date: 2026-12-15.

## Context

ADR 0026 allowed any type a list item may be — `int`, `float`, `bool`, `string`,
a class, a list, a map — as a `Channel<T>` payload. The runtime queue shares
the same 64-bit slot between tasks. A class, list or map is a mutable,
reference-counted object, so two workers could receive the same object and
mutate it without a lock. Reproduced before this change:

- `Channel<Counter>` with two workers lost increments (expected 4000, observed
  3995/3999/3996).
- `Channel<[int]>` passed `kode check`, then the compiled program aborted with a
  Rust panic in `Vec::from_raw_parts_in` (exit 133/134).

`spawn` already rejects classes, lists and maps (E0230), but its hint said they
could go through `Channel<T>`. That advice was unsafe.

## Decision

A `Channel<T>` payload type must be **sendable**:

```
sendable = int | float | bool | string | Channel<sendable>
```

Everything else — classes, lists, maps, closures, functions, tasks, bytes,
errors, optionals and generic containers — is rejected at the type annotation
and at `channel()` call checking with the new diagnostic **E0243**. Strings are
immutable and channels are internally synchronized, so those values can cross
tasks without shared mutation. Nested channels recurse through the same rule.

The check is compile-time only. No runtime operation or object layout changes,
so the runtime ABI is unchanged. The self-hosted checker implements the same
rule and diagnostic text so stage0/stage1 parity stays exact.

Alternatives rejected:

- Add a runtime lock around every class/list/map payload: large change to the
  memory model, still leaves aliasing observable, and does not fit v1.0.
- Keep the types and document the race: unsafe for a production language.

## Consequences

- Programs that used `Channel<Class>`, `Channel<[T]>` or `Channel<{K: V}>` now
  fail with E0243. Encode structured data as JSON text (`json_map(...).encode()`
  in the sender, `json_parse` in the worker); `examples/concurrency/worker.kode`
  is updated this way and keeps its output.
- A nested `Channel<Channel<int> >` payload is allowed; the parser needs a
  space between closing `>` tokens when written in source.
- New error: `E0243`, documented in `docs/reference/errors/index.md` and
  `kode explain E0243`.
- Regression tests: `tests/compile-fail/e0243_channel_{class,list,map,fn}_payload.kode`
  and `tests/compile-pass/channel_sendable_payloads.kode`.
- `Channel<T>` keeps the one-slot transfer ownership rules from ADR 0026;
  queued strings and nested channels are retained when sent and released when
  received or when the channel is dropped.
