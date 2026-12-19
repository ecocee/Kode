# Self-hosting Kode: status

**Kode is not self-hosted.** The only compiler is the Rust one (Stage 0). This
page records what exists, what is missing, and the order the remaining work has
to happen in, so progress does not have to be rediscovered.

Status date: 2026-12-16. The sequence of stages, their gates and their acceptance
tests are in [PLAN-self-hosting.md](../planning/PLAN-self-hosting.md).

## Verified baseline

The current counts are generated in [STATUS.md](../STATUS.md); do not copy them
here, because a copied table goes stale. The contracts below do not change with
the counts:

| Item | Value |
|---|---|
| Conformance run | `cargo test --workspace`, leak checking on |
| Runtime ABI marker | `kode_rt_abi_0006` (from `[workspace.metadata.kode]`) |
| Native output | LLVM object file from `clang`, linked with the system `cc` |
| Self-host parity gates | `./scripts/selfhost.sh all`; see `docs/STATUS.md` and the corpus ledger |

## Language capabilities

### COMPLETE

- **Function values and closures** — ADR 0028. `fn(int) -> int` types,
  `|x: int| x * 2` literals, calling a value, passing and returning functions,
  `xs.map(f)` / `xs.filter(f)`. Closures are one heap object holding a code
  address and their captures. Tests: `tests/run-pass/{fn_values,closures,list_map_filter}.kode`.
- **Process execution** — ADR 0029. `exec(program, args, cwd)` runs a program
  without a shell and returns `ProcessResult { code, stdout, stderr }`. This is
  the capability a Kode-written compiler needs to call `cc` and `ld`.
  Tests: `tests/run-pass/{process,process_posix}.kode`.
- **Generic functions and monomorphization** — ADR 0030. Type parameters on free
  functions, inferred at each call site; every distinct type combination becomes
  its own native function. Tests:
  `tests/run-pass/{generics,generics_nested}.kode`.
- **Bootstrap harness and its oracles** — S0. `kode tokens` and `kode ast` print
  a stable dump (text, and `--format=json`) of token text, byte spans,
  line/column and tree shape; `scripts/selfhost.sh stage0|stage1|stage2|compare`
  dumps the whole corpus through them, checks Stage 0 against itself first, and
  records wall clock and peak RSS. Format: `crates/kode-syntax/src/dump.rs`.
- **The lexer, written in Kode** — S1. `selfhost/lexer.kode` is the scanner,
  `tokens.kode` its token set and the names the dump prints, `keywords.kode` the
  keyword table, `bytes.kode` the UTF-8 width and character-class predicates,
  `strings.kode` the `${...}` hole scanner, `dump.kode` the line format and
  `main.kode` the entry point. `./scripts/selfhost.sh stage1` builds it with Stage
  0 and agrees on **393 token dumps** (text, byte spans, line/column, and the
  exit status of the cases that must fail to lex).
- **Parser, checker and MIR lowering, written in Kode** — S2-S4. The parser
  agrees with the oracle on **186/186** cases and **64/64** of the port's own
  files; the checker agrees on **195/195** code sets and **195/195** byte-identical
  reports with self-check **64/64**; MIR lowering and the interpreter agree on
  **67/67** fixtures each, ownership passes **5/5** cases with **4** injected
  mutations caught, module loading passes **3/3**, the report walk passes **5/5**,
  and the real corpus stands at **9/70** programs in scope with **61** recorded
  out of scope and **333** constructs (verified 2026-12-16).

### NOT IMPLEMENTED

- **Generic constraints and explicit type arguments.** Generic functions,
  classes and methods are monomorphised from inferred arguments; constraints and
  explicit type arguments are not implemented.
- **Fixed-width integers and binary data.** Only 64-bit `int`. No `u8`/`i32`
  families, no binary encode/decode. Byte buffers (`bytes(n)`, ADR 0043) and
  `StringBuilder` (ADR 0044) are done.
- **Integer map keys.** Maps are string-keyed by decision (ADR 0014).
- **Optional list items.** `T?` works for locals, fields, parameters, returns and
  list items (ADR 0058); a map item is still rejected (`E0219`).
- **Strong-cycle memory management.** Weak references are implemented (ADR 0038)
  so cycles can be avoided with non-owning back-edges; strong cycles still leak
  and there is no cycle collector.
- **A native code generator in Kode.** The front end and MIR lowering run in
  Kode, but there is no backend, so Stage 1 cannot build Stage 2 yet.
- **Compiler-scale standard library.** No binary IO, no process streaming, no
  timeouts and no sorting with a comparator. `stderr(...)` exists (ADR 0045), so
  the port reports diagnostics without a device file.

## Dependency order for the remaining work

1. **Fixed-width integers.** Byte buffers and `StringBuilder` are in; `u8`/`i32`
   are what is left for encoding object files and instruction words.
2. **Strong-cycle policy.** Decide how the remaining cycle leak is handled
   (collector or documented arena/weak policy) before the port models the AST
   parent pointers.
3. **Native code generation.** Follow SH-1 to SH-4 in
   [SELF_HOSTING_ROADMAP.md](../planning/SELF_HOSTING_ROADMAP.md): emit LLVM IR
   text, call clang/link through `exec`, widen corpus coverage, then build Stage 2.
4. **Bootstrap.** Run Stage 0 -> Stage 1 -> Stage 2, comparing diagnostics and
   program output, then object/binary bytes where the build is deterministic.

Detailed backend note: the LLVM path is the only one and is Stage 0. A
Kode-written backend should emit textual assembly and call `cc` through `exec`
(ADR 0029), rather than attempting to emit object files by hand. That is the
smallest path to a working Stage 1 backend and needs no FFI.

## Reproduce the current state

```sh
cargo build --workspace
cargo test --workspace                       # conformance + leak checks

./target/debug/kode run tests/run-pass/process_posix.kode
./target/debug/kode check --strict --format=json tests/compile-fail/e0208_exec_args.kode
./target/debug/kode mir tests/run-pass/closures.kode   # indirect calls
./scripts/selfhost.sh corpus
bash docs/site/build.sh
```

## Rules

Keep every stage green: `cargo test --workspace` must pass before each commit,
and the Rust compiler must remain able to build every Kode program in `tests/`.
