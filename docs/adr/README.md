# Architecture decisions

One file per decision. The number is permanent: a decision is never renumbered,
and a withdrawn decision keeps its file with a new status line.

## Numbering gaps

- **0021** is not present. It was never published. The gap is left open so that
  later references and links do not silently point at a different decision.
- **0052** is reserved by the open database-architecture change (PR #38,
  `docs/adr/0052-database-support-architecture.md`). It is not part of this
  tree yet. This repository uses 0053 and above until that change merges.
- **0051** is the MIR ownership verifier, merged in PR #37.

## Format

Each record has a title, a status, a context, a decision, consequences, and the
alternatives that were rejected. Keep the context short: link to the code and
the tests instead of repeating them.

## Index

| ADR | Decision |
| --- | --- |
| 0001 | The compiler is written in Rust |
| 0002 | Ahead-of-time native compiler |
| 0003 | Cranelift first (historical) |
| 0004 | Syntax style |
| 0005 | Reference counting |
| 0006 | No inheritance |
| 0007 | Explicit return types |
| 0008 | Block-scoped variables |
| 0009 | Strict numbers |
| 0010 | MIR is the only backend input |
| 0011 | Imported files share one namespace |
| 0012 | Errors without unwinding |
| 0013 | Optionals for heap types |
| 0014 | Maps have string keys |
| 0015 | Named arguments |
| 0016 | `fmt` only changes whitespace |
| 0017 | A dynamic `Json` value and a plain-HTTP client |
| 0018 | Router, request and response |
| 0019 | Integer bit operators |
| 0020 | Standard-library namespaces |
| 0022 | Packages and module aliases |
| 0023 | `finally` blocks |
| 0024 | Int optionals and narrowing |
| 0025 | Git dependencies |
| 0026 | Channel typing |
| 0027 | Enum printing and slices |
| 0028 | Function values and closures |
| 0029 | Process execution |
| 0030 | Generic functions |
| 0031 | Printing collections |
| 0032 | Nesting limit |
| 0033 | PostgreSQL client |
| 0034 | TLS in the runtime |
| 0035 | LLVM backend |
| 0036 | Compiler version requirement |
| 0037 | HTTP I/O model |
| 0038 | Weak references |
| 0039 | Enum payloads |
| 0040 | Generic classes |
| 0041 | Optional scalar fields |
| 0042 | AST arena |
| 0043 | Byte buffers |
| 0044 | String builder |
| 0045 | `stderr` stream |
| 0046 | Target spec |
| 0047 | Windows archive splitting |
| 0048 | `chr` raises |
| 0049 | `int` min literal |
| 0050 | Object layout v2 |
| 0051 | MIR ownership verifier |
| 0053 | Documentation hierarchy |
| 0054 | Runtime subsystem organization |
| 0055 | Test organization |
| 0056 | Kode-source standard library |
| 0057 | Sendable channel payloads |
| 0058 | Optional scalars in lists |
| 0059 | Git package dependencies |
| 0060 | Registry package dependencies |
| 0061 | Compile-time functions |
| 0062 | C FFI boundary (`extern fn`) |
| 0064 | WebAssembly (wasm32-wasi) target |
| 0065 | List methods on packed and wide lists |
| 0066 | Reclaiming reference cycles (accepted, opt-in) |
| 0067 | Removing Rust: pinned stage-0 bootstrap, fixed point, runtime port |
| 0068 | Windows program size: core-only runtime, function sections, LLD (proposed) |
| 0069 | Flat value storage, scoped bump arenas, and loop vectorization (proposed) |
| 0070 | Custom comparator for `list.sort(cmp)` |
| 0071 | C11 Tier-0 nano runtime (`libkode_rt_nano.a`) |
| 0072 | Optional scalars in closure captures |
| 0073 | Incremental checking and compilation caches |
| 0074 | Optional scalars in maps |
| 0075 | Seeded property testing (`std/prop`), `debug_assert`, and workflow tooling |
| 0076 | C FFI pointers, string parameters and named callbacks |
