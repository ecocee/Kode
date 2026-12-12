# 7. Planned (not implemented yet)

This chapter lists what the language deliberately does not do yet. It is kept
honest: things that shipped are removed from here, and the chapter that covers
them describes the behavior instead. See [PLAN-v1.md](../../planning/PLAN-v1.md) for the
current production track (M9).

**Shipped and documented elsewhere:** channels (chapter 12), `finally`, generic
functions (chapter 5), generic classes and generic methods (ADR 0040), enum
payloads with `match` and `is` (ADR 0039), `bytes(n)` buffers (ADR 0043), printing
lists and maps (chapter 8, ADR 0031), the language server with go-to-definition,
references and rename, `kode doc`, `kode doctor`, and path dependencies with
`kode.lock` (chapter 11).

Still missing, in the order the plan takes them:

- **Fixed-width integers and binary data.** Only 64-bit `int`; `u8`/`i32` are
  `E0303`, and there is no binary encode/decode. (`bytes(n)` and `StringBuilder`
  exist — ADR 0043 and ADR 0044.)
- **Cycle collection.** `weak` fields work (ADR 0038), so a cycle can be broken
  by hand. There is still no cycle collector; an unbroken strong cycle leaks.
- **Integer map keys.** Maps are string-keyed by decision (ADR 0014).
- **Optional scalars inside a container.** `int?`/`float?`/`bool?` work as locals,
  class fields, parameters and returns (ADR 0024, ADR 0041), but a list or map of
  an optional number is `E0219`.
- **Generic constraints, explicit call type arguments, generic interfaces.**
  Generic functions, classes and methods work (ADR 0040). A type annotation may
  use `Box<int>`, and constructor arguments are inferred. `first::<int>(...)` and
  constraints are still rejected.
- **Checked arithmetic.** `+ - *` wrap on overflow; checked operators are planned
  (ADR 0009, `E0315`).
- **A package registry.** Dependencies are `path` only; `kode.lock` pins them.
- **A verified Windows release.** The build path and CI job exist; a real Windows
  run must pass before a download is offered.
- **Bounded channels** (`channel(16)`), `shared` classes, and a task thread pool
  (every task is currently a thread).
- **Native code generation in the Kode port**, and the bootstrap automation
  around it. The port already lexes, parses, checks, lowers to MIR and interprets
  (64 files); it cannot emit a binary yet, which is what keeps self-hosting at R4.

**Not planned:** resource budgets (`memory 64mb`), declared effects (`uses db`) and
typed `ask` / `tool` calls. Those were M8; the project skipped M8 to focus on being a
general-purpose language first.
