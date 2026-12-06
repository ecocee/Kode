# Kode

Kode is an ahead-of-time compiled, statically typed language. A Rust front end
checks the program, lowers it to a typed mid-level IR that makes reference
counting explicit, and emits textual LLVM IR. The object is linked against a
small C-ABI runtime, producing one native executable: no virtual machine, no
garbage collector, and no runtime to install.

- Source version: **0.3.8**, runtime ABI **0006**
- Development target: **0.4.0-alpha**
- License: Apache-2.0

The language favours a small, predictable core: one 64-bit integer type,
reference-counted strings and collections, classes with interfaces rather than
inheritance, and errors as values with numeric codes. Memory is reclaimed
deterministically; a cycle currently leaks rather than being hidden, because
there is no cycle collector yet ([ADR 0038](docs/adr/0038-weak-references.md)).

## Why Kode is special

- **One binary, no runtime to install.** The compiler embeds the reference-counted
  runtime archive; the linker keeps only what the program references. A hello
  world is ~300 KB stripped, and `kode doctor` proves the compiler/runtime pair
  works on this machine.
- **Memory is deterministic.** Reference counting reclaims values the moment
  they go out of scope; there is no garbage collector, no pause, no runtime to
  tune. Every run-pass test runs with `KODE_LEAK_CHECK=1`, so a leak fails a
  test rather than surviving to a release.
- **Errors are values.** `throw`/`try`/`catch`/`finally` with numeric codes; no
  exceptions, no stack unwinding surprises. Every diagnostic has a stable
  `E0xxx`/`W0xxx` code and `kode explain` prints the full explanation.
- **Only MIR reaches the backend.** `kode-llvm` reads `MirProgram` and never
  the AST, so syntax changes cannot silently change code generation.
- **Self-hosting is real.** The compiler's lexer, parser, checker and MIR are
  being ported to Kode itself and compared byte-for-byte with the Rust compiler.
- **Small, predictable core.** One 64-bit `int`, reference-counted strings and
  collections, classes with interfaces instead of inheritance, and no hidden
  magic. The whole language fits in 13 spec chapters.

## A program

```kode
fn fib(n: int) -> int {
    if n < 2 {
        return n
    }
    return fib(n - 1) + fib(n - 2)
}

print("hello world")
for i in 0..10 {
    print("fib(${i}) =", fib(i))
}
```

```console
$ kode run examples/fib.kode
fib(0) = 0
fib(1) = 1
...
$ kode build examples/fib.kode -o fib --release
built fib
$ ./fib
```

`kode build --release` produces a ~302 KB executable for a hello-world program on
macOS arm64; the runtime archive is 12.8 MB inside the compiler and
the linker keeps only what the program references.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/setup.sh | sh
```

On macOS and Linux, `setup.sh` is the one command: it installs Kode, then
clang 15+ and a C linker (the Xcode Command Line Tools on macOS, or
`clang`/`build-essential` through the system package manager on Linux), and
ends with `kode doctor`. On macOS, click Install when Apple's Command Line
Tools window appears. `install.sh` remains the compiler-only installer when
the toolchain is already present.

```powershell
irm https://raw.githubusercontent.com/ecocee/Kode/main/setup.ps1 | iex
```

On Windows, `setup.ps1` is the one command: it installs Kode plus the LLVM
(`clang`) and MinGW-w64 (`gcc`) it needs through winget, points `KODE_CLANG` and
`KODE_CC` at them, and ends with `kode doctor`. It asks for the normal Windows
permission prompt when installing LLVM. `install.ps1` remains the compiler-only
installer when the toolchain is already present.

The installer downloads the archive for this machine from GitHub Releases,
verifies it against the release's `SHA256SUMS.txt`, installs under
`~/.local/share/kode` (`%LOCALAPPDATA%\Kode` on Windows), and puts `kode` on
`PATH`. It accepts both release layouts: the single binary, and the
self-contained SDK (`bin/kode` beside `bin/kode-codegen`, the LLD flavour and
`lib/libLLVM.*`), where the compiler needs no clang or LLVM installation. `--version <tag>`, `--update` and `--uninstall` cover the rest; see
[docs/install.md](docs/install.md) for layouts, checksum verification and
platform support.

```bash
kode --version
kode run hello.kode
```

Published: macOS arm64, Linux x86-64 (glibc, also a `.deb`), and Windows x86-64
as a preview. Linux arm64 and macOS Intel build from source.

From source:

```bash
git clone https://github.com/ecocee/Kode.git
cd Kode
cargo build --release -p kode-cli
export PATH="$PWD/target/release:$PATH"
kode doctor
```

Requirements:

- Rust 1.91 or newer.
- LLVM: `clang` 15 or newer, found on `PATH` or named by `KODE_CLANG`, plus a C
  linker driver (`cc` on macOS, `gcc` on Linux, MinGW-w64 on Windows). A
  self-contained LLVM 21.1 toolchain (`kode-codegen` and `ld64.lld`) can replace
  both; see [docs/toolchain.md](docs/toolchain.md). It is measured but not part
  of the published release.

`kode doctor` reports the compiler, backend, linker, embedded runtime ABI and
package state, and compiles a three-line program end to end. It is the first
thing to run when a build fails.

## Commands

| Command | Purpose |
| --- | --- |
| `kode run <file> [-- args]` | compile, link and run in a temporary directory |
| `kode build <file> [-o out] [--release]` | write a native executable |
| `kode check <file>` | parse and type-check without code generation |
| `kode test [path]` | run every `test` block in a file or folder |
| `kode fmt <paths...> [--check]` | format source; `--check` reports without writing |
| `kode explain <CODE>` | the full explanation for a diagnostic code |
| `kode doctor` | toolchain and runtime check, including a real compile |
| `kode target list\|add\|remove` | installed cross-compilation runtime packs |
| `kode lsp` | language server on stdio (diagnostics, hover, completion, rename) |
| `kode doc <folder> [-o dir]` | HTML reference for `pub` items |
| `kode init`, `kode new`, `kode add`, `kode remove`, `kode install` | packages |
| `kode tokens`, `kode ast`, `kode mir` | compiler debugging dumps |

Useful flags: `--format=json` for machine-readable diagnostics, `--strict` to
treat warnings as errors, `--target <name>` to build for an installed pack, and
`--debug` / `--opt=none` to separate MIR optimisation from clang optimisation
when measuring.

## How it is built

```text
source .kode
   │  kode-syntax     lexer, parser, depth guard
   ▼
AST
   │  kode-sema       name resolution, modules, type checking
   ▼
checked program
   │  kode-mir        lowering, retain/release, optimization, verification
   ▼
MIR (control-flow graph)
   │  kode-llvm       textual LLVM IR
   ▼
.clang / kode-codegen
   │  kode-link
   ▼
native executable + runtime archive
```

Three properties are enforced in code rather than left to convention:

1. **Only MIR reaches the backend.** `kode-llvm` reads `MirProgram` and has no
   access to the AST, so a change to syntax cannot silently change code
   generation (ADR 0010).
2. **The runtime contract is checked, not assumed.** The compiler embeds an
   archive whose layout tag and ABI match `kode-target`; `kode-cli`'s build
   script refuses any archive that does not carry them, and `kode doctor`
   compiles a program to prove the pair works together.
3. **Every diagnostic has a stable code.** Errors are `E0xxx`, warnings `W0xxx`;
   the set the compiler emits and the set documented in
   [docs/errors/index.md](docs/errors/index.md) are compared by
   `scripts/status.sh`.

## Performance

Measured with the release compiler on macOS arm64 (Apple silicon, 10 cores),
median of `hyperfine` runs; full method and raw data in
[benchmarks/report.md](benchmarks/report.md).

| Program | Kode | C (`-O2`) | Go | Ratio to C |
| --- | ---: | ---: | ---: | ---: |
| `loop_mod` | 12 ms | 12 ms | 30 ms | 1.01× |
| `mandel` | 17 ms | 13 ms | 15 ms | 1.36× |
| `collatz` | 255 ms | 221 ms | 298 ms | 1.15× |
| `sieve` | 30 ms | 13 ms | 22 ms | 2.29× |

These are a single machine under normal desktop load; repeated runs move by
5–15%, so treat a ratio below about 1.15× as equal. `sieve` is the known
outlier and is not within the project's 2× target. `fib`
is not comparable at default settings: the MIR inliner inlines the recursion
once before clang sees it. Like-for-like unoptimised runs
(`kode build --opt=none` against `cc -O0`) are in the report.

## Documentation

- [Language specification](docs/spec/) — 13 chapters, normative for syntax and
  semantics
- [Cheat sheet](docs/cheatsheet.md) — one page, for looking things up
- [Architecture decisions](docs/adr/) — why the memory model, backend and
  module system are what they are
- [Status](docs/STATUS.md) — what works, what does not, and the measured baseline
- [Platforms](docs/platforms.md) and [Windows](docs/windows.md)
- [LLVM distribution and Windows DX audit](docs/LLVM_DISTRIBUTION_AND_WINDOWS_DX.md)
- [Error index](docs/errors/index.md)
- [Examples](examples/README.md) — CLI tools, an HTTP service, PostgreSQL, tasks
- [Self-hosting plan](docs/PLAN-self-hosting.md) — the compiler port in Kode

## Contributing

The project is maintained by one person, so small, tested pull requests are
reviewed long before large ones. Read [CONTRIBUTING.md](CONTRIBUTING.md) before
opening one; the short version:

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./target/debug/kode fmt examples tests/run-pass --check
```

A language change needs a run-pass test, a rejection needs a compile-fail test,
and a design change needs an ADR in `docs/adr/`. Every commit carries a DCO
sign-off (`git commit -s`).

## License

Apache-2.0; see [LICENSE](LICENSE). Binaries built with Kode link the runtime
archive, which includes third-party code: redistribute
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) with them. The names "Kode" and
"Ecocee" are trademarks; see [TRADEMARKS.md](TRADEMARKS.md).
