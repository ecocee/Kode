# Status

Kode 0.3.13 is an ahead-of-time compiler for a statically typed language. The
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
| Version | 0.3.13 |
| Rust | 153 files, 44974 lines |
| Kode in the port | 64 files, 13655 lines |
| Kode in the port, examples and tests | 17992 lines |
| Run-pass / compile-fail programs | 73 / 131 |
| Run-pass programs the self-hosted walk lowers end to end | 7 / 73 (66 recorded as out of scope) |
| Error codes | 102, the same set in the compiler and in `docs/reference/errors/index.md` |
| Architecture decisions | 59 |
| Spec chapters | 13 |
<!-- generated:facts:end -->

## What works

| Area | Implemented | Evidence |
| --- | --- | --- |
| Core language | `int` (64-bit), `float`, `bool`, `string`, `bytes`; `if`, `while`, `for`, `match`; functions, closures, generics | `tests/run-pass/` |
| Collections | `[T]`, `{string: T}`, slicing, `sort`, `contains`, `index_of`, `StringBuilder` | ADR 0043, 0044 |
| Object model | classes, fields, methods, constructors, interfaces and dynamic dispatch | ADR 0006, 0020 |
| Enums | payload variants, positional destructuring, `is` narrowing | ADR 0039 |
| Optionals | `T?`, `?.`, `??`, `!`; scalars as locals, fields, parameters and returns | ADR 0024, 0041 |
| Errors | `throw`, `try` / `catch` / `finally`, numeric error codes | ADR 0012, 0023 |
| Concurrency | `spawn` / `await`, `Channel<T>`, atomic reference counts | ADR 0026 |
| Networking | HTTP/1.1 server, router, client, TLS through `rustls` | ADR 0034, 0037 |
| Database | PostgreSQL client: SCRAM-SHA-256, opportunistic TLS, pooling | ADR 0033 |
| Tooling | `run`, `build`, `check`, `test`, `fmt`, `explain`, `doctor`, `target`, `doc`, LSP | `crates/kode-cli/tests/` |
| Packages | `kode.toml`, `kode.lock`, path dependencies, `add` / `remove` / `install` | ADR 0022, `tests/packages.rs` |
| Targets | macOS arm64, Linux x86-64 and Windows x86-64 (preview) release artifacts; runtime packs for linux-aarch64 (gnu and musl), linux-x86_64, macos-arm64, windows-x86_64 | `tools/packs/`, `docs/reference/platforms.md` |

## Limits

These are deliberate boundaries of the current release, not untested guesses.
Each one is enforced by the compiler or the runtime and covered by a test.

- **One integer type.** `int` is 64-bit signed. Fixed-width numeric types (`u8`,
  `i32`) are rejected with `E0303`; `bytes` covers binary buffers.
- **Checked arithmetic by default.** `+ - *` and unary `-` trap on overflow;
  use `wrapping_*` or `saturating_*` for defined wrap or clamp behavior
  (ADR 0009).
- **Strong cycles leak.** Reference counting cannot reclaim a cycle. `weak`
  references are implemented (ADR 0038) and let users avoid cycles with a
  non-owning back-edge; strong cycles still leak and there is no cycle collector.
  `KODE_LEAK_CHECK=1` is how the test suite proves a program has no leaks;
  `benchmarks/leaks/report.md` records the strong-cycle cases.
- **TLS servers are thread-per-connection.** Plaintext servers use the event
  loop; TLS servers have a practical ceiling around 1,024 connections and RSS
  grows with connections, not request rate (ADR 0034, 0037).
- **No cycle collector, no cancellation, no `shared` classes**, and `int?` is
  rejected as a list item (`E0219`).
- **Package dependencies are paths.** `kode.lock` is written and checked, but
  there is no registry, git source or offline content-addressed cache.
- **Debug information is opt-in and partial.** `kode build -g`/`--debug` emits
  DWARF line tables and a runtime backtrace (ADR 0063). macOS uses `.dSYM` +
  `atos`, Linux uses `addr2line`, Windows prints raw addresses; imported files
  share the main file's debug entry. There is no coverage tooling. Compiler
  fuzz targets exist in `fuzz/` (`./scripts/fuzz-smoke.sh`), and CI runs ASan,
  UBSan and TSan conformance matrices.
- **C FFI is scalar-only.** `extern fn` calls `int`, `float`, `bool` and unit
  C symbols (ADR 0062); strings, pointers, buffers, callbacks and ownership
  transfer are not available (E0427).
- **Generic constraints and explicit type arguments** are not implemented;
  generic functions and classes are monomorphised from inferred arguments.
- **Self-hosting is a front end only.** `selfhost/` implements the lexer, parser,
  checker and MIR in Kode and is compared byte for byte with the Rust compiler.
  It has no code generator, so Stage 1 cannot build Stage 2.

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
  Markdown with AWK and is not run by CI, so a broken link there is found by a
  reader. `docs/` itself is plain Markdown and is reviewed with the code.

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
Measured by `./scripts/status.sh --verify` at `076b3f9 + uncommitted changes` on Darwin arm64, 2026-12-02.

| Check | Result |
| --- | --- |
| `cargo test --workspace` | passed — 281 passed, 0 failed |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo fmt --all --check` (not a CI gate) | clean |
| `kode fmt examples tests/run-pass --check` | clean |
| `./scripts/selfhost.sh readiness` | ok — R4 checker: 170/170 cases, name resolution and modules; work packets: 11 met, 2 blocked |
<!-- generated:runs:end -->
