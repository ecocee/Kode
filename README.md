<p align="center">
  <img src="docs/assets/banner.svg" alt="Kode — build small, ship native" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ecocee/Kode/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ecocee/Kode?style=flat-square&color=3b82f6"></a>
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square"></a>
  <img alt="macOS and Linux; Windows preview" src="https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows%20preview-6366f1?style=flat-square">
  <a href="docs/README.md"><img alt="Documentation map" src="https://img.shields.io/badge/docs-map-0ea5e9?style=flat-square"></a>
  <a href="https://github.com/ecocee/Kode/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/ecocee/Kode?style=flat-square&color=ca8a04"></a>
</p>

<p align="center"><b>Write. Compile. Ship.</b></p>

<p align="center">A small, statically typed language that compiles to one native binary.</p>

Kode keeps the language small and the result simple. You write a `.kode` file,
one command compiles it, and you get an executable with no VM, no garbage
collector and no runtime to install beside it.

<p align="center">
  <a href="https://github.com/ecocee/Kode/releases/latest"><img alt="Download Kode for macOS arm64" src="https://img.shields.io/badge/macOS-arm64-111827?style=for-the-badge&logo=apple&logoColor=white"></a>
  <a href="https://github.com/ecocee/Kode/releases/latest"><img alt="Download Kode for Linux x86-64" src="https://img.shields.io/badge/Linux-x86__64-111827?style=for-the-badge&logo=linux&logoColor=white"></a>
  <a href="https://github.com/ecocee/Kode/releases/latest/download/Kode-Setup.exe"><img alt="Download Kode-Setup.exe for Windows" src="https://img.shields.io/badge/Windows-Kode--Setup.exe-2563eb?style=for-the-badge&logo=windows&logoColor=white"></a>
</p>
<p align="center"><sub>Click to open the latest release page and pick your platform, or use the one-line setup below. Linux also ships a <code>.deb</code>. Windows is a preview target and the installer is unsigned, so SmartScreen will warn the first time.</sub></p>

## Install

**macOS or Linux** — one line in a terminal:

```bash
curl -fsSL https://kode.ecocee.in/setup.sh | sh
```

**Windows (Preview)** — one line in PowerShell:

```powershell
irm https://kode.ecocee.in/setup.ps1 | iex
```

That is the whole setup: the script installs Kode, installs the `clang` it
needs, and finishes with `kode doctor`. On macOS, click **Install** when Apple
asks for the Command Line Tools.

Check that it worked:

```console
$ kode --version
kode 0.3.15
$ kode doctor
```

Already have clang and a C linker? Then `https://kode.ecocee.in/install.sh` (or
`https://kode.ecocee.in/install.ps1` on Windows) installs just the compiler. Add
`--version <version>` to install a specific release, `--update` to upgrade and
`--uninstall` to remove it. Paths, checksums, offline installs and supported
platforms are in [docs/guides/install.md](docs/guides/install.md).

Every version, with its checksums and the Windows installer, is on the
[releases page](https://github.com/ecocee/Kode/releases).

## Uninstall

**macOS or Linux:**

```sh
curl -fsSL https://kode.ecocee.in/install.sh | sh -s -- --uninstall
```

If installed via `.deb`, use `sudo apt remove kode`.

**Windows (PowerShell):**

```powershell
& ([scriptblock]::Create((irm https://kode.ecocee.in/install.ps1))) -Uninstall
```

If installed via `Kode-Setup.exe`, uninstall **Kode** from **Windows Settings → Apps → Installed apps**.

## What's new in 0.3.15

- **Checked integer arithmetic.** `+`, `-`, `*` and unary `-` trap on overflow
  (E0315). Use `wrapping_*`, `saturating_*` or `checked_*` for defined behavior.
- **Optional scalars in lists.** `[int?]`, `[float?]` and `[bool?]` compile and
  run; maps of optional scalars remain E0219.
- **Channel payloads must be sendable.** Classes, lists, maps and functions are
  rejected with E0243, so two tasks cannot share mutable data by accident.
- **Memory and task fixes.** Weak self-links and nested weak drops no longer
  crash; large `spawn` argument blocks and closures no longer panic.
- **One version source and clearer docs.** `[workspace.metadata.kode]` in
  `Cargo.toml` is validated by `scripts/version.py`, and the active docs were
  corrected to match the compiler.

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
hello, world!
```

Or build a native executable:

```console
$ kode build hello.kode -o hello --release
built hello
$ ./hello
hello, world!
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
- **Catchable errors with stable codes.** `throw`, `try`, `catch` and `finally`;
  every error and warning has a numeric code (`E0220`) that `kode explain`
  describes and `--format=json` hands to editors.
- **A small language.** One integer type, strings, lists, maps, classes,
  enums, generics and modules. It fits on one [cheat sheet](docs/reference/cheatsheet.md).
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
| get running from an empty machine | [Getting started](docs/guides/getting-started.md) |
| install or pin a release | [Installation](docs/INSTALLATION.md) |
| understand version numbers and ABI | [Versioning](docs/VERSIONING.md) |
| learn the language quickly | [Cheat sheet](docs/reference/cheatsheet.md) |
| read the exact rules | [Language specification](docs/reference/spec) |
| see working programs | [Examples](examples/README.md) |
| know what works today and the feature-support matrix | [Status](docs/STATUS.md) |
| get help or report a problem | [Support](SUPPORT.md) |
| use my editor | [Editors and the LSP](docs/guides/editors.md) |
| see performance numbers | [Benchmarks](benchmarks/report.md) |
| understand the design | [Architecture](docs/architecture/compiler.md) |
| read the decision records | [Architecture decisions](docs/adr/) |

The [documentation map](docs/README.md) lists every guide in the repository, in
one place.

## Known limitations

Kode is a 0.x compiler. The list below is the honest state; the full register
with evidence and owners is in [docs/planning/PRODUCTION_READINESS.md](docs/planning/PRODUCTION_READINESS.md).

- **No JIT, no shared runtime.** Programs are ahead-of-time compiled; each
  binary carries the runtime functions it uses.
- **No garbage collector.** Memory is reference counted; cyclic structures need
  `weak` to avoid leaks.
- **Channels carry plain values only.** A `Channel<T>` payload must be `int`,
  `float`, `bool`, `string`, or a channel of those (E0243); encode structured
  data as JSON text.
- **Maps of optional scalars are not supported yet.** Lists of `int?`, `float?`
  and `bool?` work (each item is a 16-byte value-and-flag pair, ADR 0058); a
  `{string: int?}` map is still E0219.
- **Checked integer arithmetic by default.** `+`, `-`, `*` and unary `-` trap
  on overflow; use `wrapping_*` or `saturating_*` for defined behavior.
- **Scalar-only C FFI** (`extern fn`) and opt-in debug info/backtraces; pointers, callbacks and foreign ownership are not supported yet.
- **Self-hosted compiler is front-end only** (lexer through MIR); no code
  generator yet.
- **Windows is a preview target.** CI builds and smoke-tests it, but released
  binaries are still mostly not run by hand on Windows.
- **PostgreSQL is built in today.** Moving it to an official package is a
  documented design target, not done yet; see [docs/database.md](docs/database.md).
- **TLS servers are thread-per-connection.** Plaintext servers use the event
  loop; TLS throughput is bounded by connection count (ADR 0034, 0037).

## Contributing

Small, tested pull requests are the fastest to review — read
[CONTRIBUTING.md](CONTRIBUTING.md) first. Development setup and local checks are
in [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) and [docs/TESTING.md](docs/TESTING.md).
A language change needs a test, a new design needs an ADR, and every commit needs
a DCO sign-off (`git commit -s`).

## Spread the word

Kode is maintained by one person, so a star and a share go a long way: they are
how the next person finds the project.

<p align="center">
  <a href="https://github.com/ecocee/Kode"><img alt="Star Kode on GitHub" src="https://img.shields.io/badge/Star_on_GitHub-111827?style=for-the-badge&logo=github&logoColor=white"></a>
  <a href="https://twitter.com/intent/tweet?url=https%3A%2F%2Fgithub.com%2Fecocee%2FKode&text=Kode%20%E2%80%94%20a%20small%2C%20statically%20typed%20language%20that%20compiles%20to%20one%20native%20binary."><img alt="Share Kode on X" src="https://img.shields.io/badge/Share_on_X-000000?style=for-the-badge&logo=x&logoColor=white"></a>
  <a href="https://news.ycombinator.com/submitlink?u=https%3A%2F%2Fgithub.com%2Fecocee%2FKode&t=Kode"><img alt="Submit Kode to Hacker News" src="https://img.shields.io/badge/Hacker_News-ff6600?style=for-the-badge&logo=ycombinator&logoColor=white"></a>
  <a href="https://www.reddit.com/submit?url=https%3A%2F%2Fgithub.com%2Fecocee%2FKode&title=Kode%20%E2%80%94%20a%20small%20language%20that%20compiles%20to%20one%20native%20binary"><img alt="Share Kode on Reddit" src="https://img.shields.io/badge/Reddit-ff4500?style=for-the-badge&logo=reddit&logoColor=white"></a>
</p>

## License

[Apache-2.0](LICENSE). Binaries built with Kode link a runtime that includes
third-party code, so ship
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) with them. "Kode" and "Ecocee"
are trademarks; see [TRADEMARKS.md](TRADEMARKS.md).

<p align="center"><sub>Kode 0.3.15 · runtime ABI 0006 · made by <a href="https://github.com/ecocee">Ecocee</a></sub></p>
