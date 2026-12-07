<p align="center">
  <img src="docs/assets/banner.svg" alt="Kode — one file in, one native binary out" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ecocee/Kode/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ecocee/Kode?style=flat-square&color=3b82f6"></a>
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square"></a>
  <img alt="macOS, Linux and Windows" src="https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-6366f1?style=flat-square">
  <a href="docs/README.md"><img alt="Documentation map" src="https://img.shields.io/badge/docs-map-0ea5e9?style=flat-square"></a>
</p>

<p align="center"><b>A small, statically typed language that compiles to one native binary.</b></p>

Kode keeps the language small and the result simple. You write a `.kode` file,
one command compiles it, and you get an executable with no VM, no garbage
collector and no runtime to install beside it.

## Install

**macOS or Linux** — one line in a terminal:

```bash
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/setup.sh | sh
```

**Windows** — one line in PowerShell:

```powershell
irm https://raw.githubusercontent.com/ecocee/Kode/main/setup.ps1 | iex
```

That is the whole setup: the script installs Kode, installs the `clang` it
needs, and finishes with `kode doctor`. On macOS, click **Install** when Apple
asks for the Command Line Tools.

Check that it worked:

```console
$ kode --version
kode 0.3.9
```

Already have clang and a C linker? Then `install.sh` (or `install.ps1` on
Windows) installs just the compiler. Add `--version 0.3.9` to install a
specific release, `--update` to upgrade and `--uninstall` to remove it.
Paths, checksums, offline installs and supported platforms are in
[docs/install.md](docs/install.md).

Every version, with its checksums and the Windows installer, is on the
[releases page](https://github.com/ecocee/Kode/releases).

## Hello, Kode

Create a file called `hello.kode`:

```kode
fn greet(name: string) {
    print("hello, ${name}!")
}

greet("world")
```

Run it:

```console
$ kode run hello.kode
hello, world
```

Or build a native executable:

```console
$ kode build hello.kode -o hello --release
built hello
$ ./hello
hello, world
```

## Commands

| You want to… | Type this |
| --- | --- |
| run a file | `kode run hello.kode` |
| build an executable | `kode build hello.kode -o hello --release` |
| check without building | `kode check hello.kode` |
| run the `test` blocks | `kode test` |
| format your source | `kode fmt .` |
| look up an error code | `kode explain E0220` |
| fix a broken setup | `kode doctor` |

`kode --help` lists everything else, including the language server (`kode lsp`)
and the HTML docs generator (`kode doc`).

## Why Kode

- **One binary.** Programs are compiled to native code and linked against a
  small runtime; nothing else is needed on the machine that runs them.
- **Predictable memory.** Values are reference counted and freed the moment they
  go out of scope — no garbage collector, no pauses.
- **Errors are values.** `throw`, `try`, `catch` and `finally`, each with a
  stable code that `kode explain` can describe.
- **A small language.** One integer type, strings, lists, maps, classes,
  enums, generics and modules. It fits on one [cheat sheet](docs/cheatsheet.md).
- **Readable diagnostics.** Every error and warning has a code, a hint, and
  `--format=json` for editors.

## From source

```bash
git clone https://github.com/ecocee/Kode.git
cd Kode
cargo build --release -p kode-cli
export PATH="$PWD/target/release:$PATH"
kode doctor
```

You need Rust 1.91 or newer, plus `clang` 15+ and a C linker (`cc` on macOS,
`gcc` on Linux, MinGW-w64 on Windows).

## Learn more

| I want to… | Start here |
| --- | --- |
| learn the language quickly | [Cheat sheet](docs/cheatsheet.md) |
| read the exact rules | [Language specification](docs/spec/) |
| see working programs | [Examples](examples/README.md) |
| know what works today | [Status](docs/STATUS.md) |
| use my editor | [Editors and the LSP](docs/editors.md) |
| see performance numbers | [Benchmarks](benchmarks/report.md) |
| understand the design | [Architecture decisions](docs/adr/) |

The [documentation map](docs/README.md) lists every guide in the repository, in
one place.

## Contributing

Small, tested pull requests are the fastest to review — read
[CONTRIBUTING.md](CONTRIBUTING.md) first. A language change needs a test, a new
design needs an ADR, and every commit needs a DCO sign-off (`git commit -s`).

## License

[Apache-2.0](LICENSE). Binaries built with Kode link a runtime that includes
third-party code, so ship
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) with them. "Kode" and "Ecocee"
are trademarks; see [TRADEMARKS.md](TRADEMARKS.md).

<p align="center"><sub>Kode 0.3.9 · runtime ABI 0006 · made by <a href="https://github.com/ecocee">Ecocee</a></sub></p>
