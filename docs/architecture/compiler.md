# Architecture

Kode is an ahead-of-time compiler written in Rust. It reads `.kode` source,
type-checks it, lowers it to its own intermediate representation, emits textual
LLVM IR, asks `clang` for an object file, and links that against a runtime
archive into one native executable. There is no interpreter or virtual machine in
the shipped path, and no LLVM libraries are linked into `kode` itself.

```
hello.kode
   │  crates/kode-syntax/src/lexer.rs
   ▼
tokens ─────────────────────── kode tokens
   │  crates/kode-syntax/src/parser/
   ▼
AST (arena) ────────────────── kode ast
   │  crates/kode-sema/src/check/
   ▼
typed AST, const values ────── kode check   (--format=json for editors)
   │  crates/kode-mir/src/lower/            reference counts inserted here
   ▼
MIR: functions, basic blocks ─ kode mir
   │  crates/kode-llvm/src/lower.rs
   ▼
textual LLVM IR (.ll)
   │  crates/kode-llvm/src/clang.rs → clang 15+ (or bundled kode-codegen)
   ▼
object file
   │  crates/kode-link/src/link.rs + the runtime archive embedded in `kode`
   ▼
one native executable
```

Everything above is checked by the compiler tests and the conformance suite: the
debug commands print each stage, and `kode build examples/basics/hello.kode
--release` produces a small native binary on macOS arm64 (size budgets are
checked by `tools/size-gate.sh`; the measured status block is in
[STATUS.md](../STATUS.md)).

## Crates

| Crate | Owns |
| --- | --- |
| `kode-syntax` | tokens, lexer, parser, AST arena, `kode tokens` and `kode ast` dumps |
| `kode-sema` | name resolution, type checking, const folding, the builtin table, error codes |
| `kode-mir` | MIR construction, ownership and reference-count insertion, MIR optimizer |
| `kode-llvm` | MIR → textual LLVM IR, and the `clang` invocation |
| `kode-link` | linking the object with the runtime archive, per platform |
| `kode-toolchain` | finding `clang`/`cc` (or the bundled `kode-codegen`), target packs |
| `kode-rt` | the runtime: objects, strings, lists, maps, JSON, HTTP, TLS, Postgres |
| `kode-target` | target specs and platform names |
| `kode-diagnostics` | spans, diagnostics, the text and JSON renderers |
| `kode-cli` | the `kode` binary: driver, fmt, test runner, explain, doc, LSP, packages |

`AGENTS.md` maps a change to the files it belongs in; this page describes what
those files do.

## 1. Lexing

`kode-syntax/src/lexer.rs` turns UTF-8 source into tokens with byte spans and
line/column positions. It handles keywords, numbers in four bases, strings with
`${}` interpolation (the hole is lexed and parsed recursively), comments and the
line-continuation rules. A leading byte-order mark is skipped; a mark anywhere
else is `E0007`.

```console
$ kode tokens /tmp/trace.kode
0..2	1:1	Fn	fn
3..6	1:4	Ident	add
6..7	1:7	LParen	(
7..8	1:8	Ident	a
```

## 2. Parsing

`kode-syntax/src/parser/` is a recursive-descent parser over an arena of nodes
(`crates/kode-syntax/src/ast/`). Statements end at a newline; a line continues
after a binary operator, inside parentheses, or after a trailing comma. The
parser records spans on every node, recovers at statement boundaries after an
error, and reports each problem once.

```console
$ kode ast /tmp/trace.kode
Program expr_count=7
  Fn name="add" name_span=3..6 pub=false span=0..6
    Param name="a" name_span=7..8
      TypeName name="int" span=10..13
```

The arena is a decision, not an implementation detail: ADR 0042 explains why
nodes are index-addressed instead of a tree of `Box`es.

## 3. Checking

`kode-sema` walks the whole program (every module lands in one namespace, ADR
0011). It resolves names, types every expression, folds constants, checks
`return`/`throw`/narrowing, and produces either a `Checked` table or a list of
`Diagnostic`s. Every diagnostic has a stable code (`E0xxx`, warnings `W0xxx`), a
message, a span, and usually a help line; `kode explain` reads the same code
table, and `--format=json` renders it for editors.

Builtins live in one table, `kode-sema/src/std_fns.rs`: name, receiver, parameter
types, return type, whether the call can raise and the runtime symbol it lowers
to. A throwing runtime function whose row does not say `throws` has no landing
pad at the call site, so the two must move together; `crates/kode-cli/tests/
throwing_builtins.rs` calls every throwing builtin with a bad argument and fails
if the error is not caught.

Generics are monomorphised from the types at the call site (ADR 0030); there are
no explicit type arguments or constraints yet.

## 4. MIR

`kode-mir/src/lower/` turns the typed AST into a control-flow graph of functions,
basic blocks and temporaries. Two things happen here that the AST does not show:

- **Ownership.** `kode-mir/src/lower/mod.rs` states the rules; the lowerer
  inserts `retain`/`release` pairs so heap values are freed at the last use.
- **Lowering of builtins and collections.** `expr.rs` and `data.rs` shape calls,
  indexing, closures and errors into the small MIR instruction set; `ir.rs`
  registers runtime symbols.

```console
$ kode mir /tmp/trace.kode
fn add(_0: int, _1: int) -> int {
    let _2: int
    let _3: int
  bb0:
    _2 = 0
    _3 = 0
    _2 = add _0, _1
    _3 = _2
    goto bb1
  bb1:
    return _3
  bb2:
    unreachable
}
```

The MIR is the only input the backend accepts (ADR 0010). `kode mir` prints it,
which is the fastest way to see what the compiler did with a program before
blaming the backend.

## 5. LLVM IR and object code

`kode-llvm/src/lower.rs` writes textual LLVM IR: `i64` for `int`, `double` for
`float`, `i8` for `bool`, a checked-division helper, and shifts that produce 0
when the count reaches 64. Locals are allocas in the entry block and every read
is a `load`; clang's `mem2reg` turns them into registers at `-O2`, which keeps
this file small and readable.

No LLVM library is linked into the compiler: the `.ll` text is written to a file
and handed to a driver (`crates/kode-llvm/src/clang.rs`). That driver is `clang`
15 or newer from `PATH`, the program named by `KODE_CLANG`, or the
`kode-codegen` binary that ships inside a managed SDK installation
(`kode-toolchain/src/codegen.rs`). `kode doctor` prints which one it found and
fails if none works.

## 6. Linking

`kode-link/src/link.rs` links the object with the runtime and the platform's
system libraries (`pc`/`cc` on macOS and Linux, MinGW-w64 `gcc` with `-static` on
Windows). The runtime archive is embedded in the `kode` binary, so a build needs
nothing on the machine except the linker and the archives the target needs.
`kode target list` shows what the installation can build for.

The result is one file. A program does not load a shared runtime, and nothing in
the executable depends on Kode being installed.

## 7. The runtime

`kode-rt` is a C-ABI static library. Heap values carry a header and a reference
count (`crates/kode-rt/src/object.rs`, `kode_retain`/`kode_release`); strings,
lists, maps and objects are freed at the last release. Reference counts on
threads that share values are atomic, which is what makes `spawn`/`await` and
channels safe (ADR 0026).

Two contracts are worth knowing:

- **Layout and ABI.** The runtime exposes a marker string
  (`kode-layout/abi=0006/layout=3/hdr=16/rc=0/kind=8/refmask=16/weakmask=24/weakrc=32/field=40/mask=bitset64/ext=16/list=list-v1/len=16/cap=24/data=32/map=map-v1/mapptr=16`)
  that the compiler and `kode doctor` both check, so a mismatched runtime is
  refused instead of misread. The record covers the class base (fields at 40,
  after the weak mask and weak count), lists and maps. The compiler compares
  the whole record, including archives given through `KODE_RT_LIB` and pack
  archives, not only the one embedded in the compiler. Changing that layout is
  an ABI change and needs an ADR.
- **Leak checks.** With `KODE_LEAK_CHECK=1`, the runtime counts live objects and
  reports any that survive to exit (`crates/kode-rt/src/lib.rs`). The conformance
  suite sets it for every run-pass program, so a retain/release regression fails
  a test rather than a release.

Reference counting cannot reclaim strong cycles. `weak` references are
implemented under ABI 0006 (ADR 0038) so back-edges can be non-owning; a strong
cycle built from owning fields still leaks and no cycle collector is present.
That, and the rest of the runtime's limits, are listed in
[STATUS.md](../STATUS.md).

## 8. The self-hosted port

`selfhost/` is a second implementation of the front end, written in Kode: lexer,
parser, checker, a MIR walk with a small interpreter, and the report walk behind
the corpus ledger. It is compared byte for byte with the Rust compiler by
`scripts/selfhost.sh`:

| Gate | Compares |
| --- | --- |
| `stage0` | dumps the corpus with the Rust compiler as the oracle, twice, so the oracle itself is proven stable |
| `stage1` | token dumps from the port against Stage 0 over the whole corpus |
| `parse` | trees and diagnostics, case by case, including every `tests/compile-fail` program |
| `check` | error codes against the oracle over `tests/{compile-fail,run-pass}`, plus the port's own source |
| `mir`, `run` | MIR dumps and interpreter output/exit codes against `selfhost/spec/run` |
| `own` | the owning interpreter's shadow counts, silent on the stress cases and loud when a lowering drops a retain |
| `modules` | whole multi-file programs, every file's imports lowered in the oracle's order |
| `report`, `corpus` | the per-program unsupported-construct list, and the same checks over `tests/run-pass` with the ledger regenerated |

The port has no code generator, so Stage 1 cannot build Stage 2 yet, and it
lowers 9 of the 70 run-pass programs end to end; the other 61 are recorded in
`selfhost/spec/corpus-out-of-scope.txt` with the construct that stopped each one.
The plan and the remaining stages are in
[PLAN-self-hosting.md](../planning/PLAN-self-hosting.md) and
[SELF_HOSTING_ROADMAP.md](../planning/SELF_HOSTING_ROADMAP.md).

## What this page does not cover

Performance numbers live in [benchmarks/report.md](../../benchmarks/report.md) with
the commands that produced them. What is implemented, partial or planned is
[STATUS.md](../STATUS.md). Why each design was chosen is the [ADR
directory](../adr); ADR 0009 (numbers), 0010 (MIR-only backend), 0012 (errors),
0019 (bit operators), 0038 (weak references) and 0042 (AST arena) are the ones
to read first.

## Adding a feature

1. Write the test program (`tests/run-pass` or `tests/compile-fail`).
2. Token and lexer, AST node, parser rule.
3. Type rules in `kode-sema`, with error codes.
4. Lowering in `kode-mir` (and the ownership rules if it creates strings or objects).
5. Backend support only if MIR gained a new instruction.
