# Status

Kode 0.3.16 is an ahead-of-time compiler for a statically typed language. The
front end (lexer, parser, checker, MIR) is Rust; code generation is textual LLVM
IR assembled by clang or by the bundled `kode-codegen`; compiled programs link a
C-ABI runtime archive with reference-counted heap values. The development target
is 0.4.0-alpha.

This page is the source of truth for what is implemented. Section "Measured
baseline" is generated from the tree by `./scripts/status.sh`; CI fails when it is
stale. Everything else is hand-written and should be changed with the code it
describes.

## Measured baseline

<!-- generated:facts:begin -->
| Measure | Value |
| --- | --- |
| Version | 0.3.16 |
| Rust | 170 files, 53192 lines |
| Kode in the port | 68 files, 15673 lines |
| Kode in the port, examples and tests | 20230 lines |
| Run-pass / compile-fail programs | 80 / 138 |
| Run-pass programs the self-hosted walk lowers end to end | 8 / 80 (72 recorded as out of scope) |
| Error codes | 106, the same set in the compiler and in `docs/reference/errors/index.md` |
| Architecture decisions | 68 |
| Spec chapters | 13 |
<!-- generated:facts:end -->

## What works

| Area | Implemented | Evidence |
| --- | --- | --- |
| Core language | `int` (64-bit), `float`, `bool`, `string`, `bytes`; `if`, `while`, `for`, `match`; functions, closures, generics | `tests/run-pass/` |
| Collections | `[T]`, `{string: T}`, slicing, `sort`, `contains`, `index_of`, `StringBuilder` | ADR 0043, 0044 |
| Object model | classes, fields, methods, constructors, interfaces and dynamic dispatch | ADR 0006, 0020 |
| Enums | payload variants, positional destructuring, `is` narrowing | ADR 0039 |
| Optionals | `T?`, `?.`, `??`, `!`; scalars as locals, fields, parameters, returns and list items | ADR 0024, 0041, 0058 |
| Errors | `throw`, `try` / `catch` / `finally`, numeric error codes | ADR 0012, 0023 |
| Concurrency | `spawn` / `await`, `Channel<T>`, atomic reference counts | ADR 0026 |
| Networking | HTTP/1.1 server, router, client, TLS through `rustls` | ADR 0034, 0037 |
| Database | PostgreSQL client: SCRAM-SHA-256, opportunistic TLS, pooling | ADR 0033 |
| Tooling | `run`, `build`, `check`, `test`, `fmt`, `explain`, `doctor`, `target`, `doc`, LSP | `crates/kode-cli/tests/` |
| Packages | `kode.toml`, `kode.lock`, path, pinned Git and registry dependencies, `add` / `remove` / `install` | ADR 0022, 0059, 0060, `tests/packages.rs` |
| Targets | macOS arm64, Linux x86-64 and Windows x86-64 (preview) release artifacts; runtime packs for linux-aarch64 (gnu and musl), linux-x86_64, macos-arm64, windows-x86_64 | `tools/packs/`, `docs/reference/platforms.md` |

## Feature-support matrix

| Capability | Status | Notes |
| --- | --- | --- |
| Core language, type checker, MIR and LLVM code generation | Stable (0.x) | covered by conformance and leak-checked runs |
| Lists, maps, strings, classes, enums, interfaces, generics | Stable (0.x) | maps are string-keyed; generic constraints are not implemented |
| Errors and optionals | Stable (0.x) | `try`/`catch`/`finally`, `T?`; optional scalar map items remain E0219 |
| Checked arithmetic | Stable (0.x) | overflow traps by default; `wrapping_*`/`saturating_*` explicit |
| CLI, formatter, `kode explain`, `kode doctor`, path packages | Stable (0.x) | registry and git dependencies are not implemented |
| Concurrency (`spawn`/`await`, channels) | Experimental | sendable payloads only; no cancellation or `shared` classes |
| HTTP/TLS server and client, PostgreSQL client | Experimental | TLS servers are thread-per-connection; PostgreSQL is built in today |
| LSP and editor integration | Experimental | diagnostics, hover, formatting and code actions; not a full IDE server |
| Windows x86-64 | Experimental (preview) | CI builds; `Kode-Setup.exe` install, `kode doctor` and hello build/run passed by hand on Windows 11; binary unsigned |
| Self-hosted compiler | Partial | lexer, parser, checker, MIR, the runtime ABI table and a first LLVM IR emitter slice in Kode; no full code generator or bootstrap |
| Runtime packs and managed SDK | Partial | packs exist for listed targets; automatic SDK release is not enabled |
| Cycle collector (opt-in) | Experimental | `KODE_CYCLE_COLLECT=1`; trial deletion at exit; single-threaded class cycles only |
| DWARF debug info, backtraces, C FFI, registry | Planned | see [planning/ROADMAP.md](planning/ROADMAP.md) and [PRODUCTION_READINESS.md](planning/PRODUCTION_READINESS.md) |
| Fixed-width integers, binary IO, VM/JIT/shared runtime, map optional scalar items | Unsupported | deliberate boundaries; "no" means rejected or not provided |

## Limits

These are deliberate boundaries of the current release, not untested guesses.
Each one is enforced by the compiler or the runtime and covered by a test.

- **One integer type.** `int` is 64-bit signed. Fixed-width numeric types (`u8`,
  `i32`) are rejected with `E0303`; `bytes` covers binary buffers.
- **Checked arithmetic by default.** `+ - *` and unary `-` trap on overflow;
  use `wrapping_*` or `saturating_*` for defined wrap or clamp behavior
  (ADR 0009).
- **Strong cycles leak by default.** Reference counting cannot reclaim a cycle.
  `weak` references are implemented (ADR 0038) and let users avoid cycles with a
  non-owning back-edge. Strong cycles still leak by default. Setting
  `KODE_CYCLE_COLLECT=1` runs an opt-in trial-deletion pass at exit (ADR 0066):
  it collects cycles among class instances in single-threaded programs, leaves
  cycles through lists or maps alone, and skips collection once a background
  thread has started. `KODE_LEAK_CHECK=1` is how the test suite proves a program
  has no leaks; `benchmarks/leaks/report.md` records the strong-cycle cases.
- **TLS servers are thread-per-connection.** Plaintext servers use the event
  loop; TLS servers have a practical ceiling around 1,024 connections and RSS
  grows with connections, not request rate. Above the cap, plaintext clients
  receive 503 with `Connection: close`, while TLS connections close before the
  handshake (ADR 0034, 0037).
- **No cancellation, no default cycle collection, no `shared` classes**, and
  `int?` is rejected as a map item (`E0219`). The opt-in collector is described
  under strong cycles above.
- **Package dependencies are paths.** `kode.lock` is written and checked, but
  there is no registry, git source or offline content-addressed cache.
- **No debug information.** Runtime errors carry a line number; there is no
  DWARF emission or backtrace decoder and no coverage tooling. Compiler fuzz
  targets exist in `fuzz/` (`./scripts/fuzz-smoke.sh`), and CI runs ASan, UBSan
  and TSan conformance matrices.
- **No C FFI.** There is no `extern fn`.
- **Generic constraints and explicit type arguments** are not implemented;
  generic functions and classes are monomorphised from inferred arguments.
- **Self-hosting is incomplete.** `selfhost/` implements the lexer, parser,
  checker and MIR in Kode and is compared byte for byte with the Rust compiler.
  `selfhost/llvm.kode` emits LLVM IR for a first slice (functions, int/bool
  arithmetic, calls, `if`/`while` and `return`, compared with the Rust backend's
  program output); lists, classes, floats, general runtime calls and
  checked-overflow traps are refused. There is no full code generator or
  bootstrap, so Stage 1 cannot build Stage 2 (ADR 0067 is the Rust removal plan).

## Verification

```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
./target/debug/kode fmt examples tests/run-pass --check
./target/debug/kode doctor
./scripts/selfhost.sh readiness
```

The suite runs compiled programs with `KODE_LEAK_CHECK=1`, so a reference-count
regression fails a test instead of surviving to a release. `tools/size-gate.sh`
checks the compiler, the SDK and each runtime pack against the budgets in
`docs/guides/toolchain.md`.

## Known technical debt

Recorded here because it is real, not because it is scheduled.

- **`unsafe` context in the runtime.** 635 operations rely on the implicit
  `unsafe` context of an enclosing `unsafe fn`. The
  `unsafe_op_in_unsafe_fn` lint would make the required blocks explicit, but
  doing so is an audit of every one of those sites, so the lint stays off
  rather than downgraded to a warning that everyone ignores.
- **Two SHA-256 implementations.** `crates/kode-rt/src/sha256.rs` (SCRAM) and
  `crates/kode-toolchain/src/sha256.rs` (pack digests) cannot share code: the
  runtime must not depend on build tooling. Both are tested against published
  vectors.
- **Two large modules.** `crates/kode-sema/src/check/expr.rs` (2,234 lines) and
  `crates/kode-rt/src/http_wire.rs` (1,797 lines) are the next split
  candidates. They are cohesive today; splitting them without an ownership
  boundary would only add indirection.
- **The documentation site is hand-rolled.** `docs/site/build.sh` renders
  Markdown with AWK. `scripts/check-links.py` builds it in a temporary directory
  and checks `index.html` and its internal links, but the layout and renderer are
  still mostly checked by hand. `docs/` itself is plain Markdown and is reviewed
  with the code.

## Repository layout

| Path | Contents |
| --- | --- |
| `crates/kode-syntax` | lexer, AST, parser, depth guard |
| `crates/kode-sema` | name resolution, modules, type checking |
| `crates/kode-mir` | MIR, lowering with retain/release, optimizer, verifier |
| `crates/kode-llvm` | MIR to textual LLVM IR, clang driver |
| `crates/kode-link` | linker driver and runtime archive resolution |
| `crates/kode-toolchain` | code generator and linker discovery, target packs |
| `crates/kode-rt` | runtime: objects, strings, collections, HTTP, TLS, PostgreSQL |
| `crates/kode-cli` | the `kode` binary: commands, driver, LSP, packages |
| `crates/kode-target` | triples, data layouts, the runtime record |
| `crates/kode-diagnostics` | spans, diagnostics, text and JSON rendering |
| `selfhost/` | the compiler port written in Kode |
| `tests/` | run-pass, compile-fail, and the Rust integration harnesses |
| `docs/adr/` | architecture decisions, one per design choice |

## Last verification run

<!-- generated:runs:begin -->
Measured by `./scripts/status.sh --verify` at `d104c8d + uncommitted changes` on Darwin arm64, 2026-12-19.

| Check | Result |
| --- | --- |
| `cargo test --workspace` | passed — 360 passed, 0 failed |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo fmt --all --check` | clean |
| `kode fmt examples tests/run-pass --check` | clean |
| `./scripts/selfhost.sh readiness` | ok — R4 checker: 200/200 cases, name resolution and modules; work packets: 11 met, 2 blocked |
<!-- generated:runs:end -->
