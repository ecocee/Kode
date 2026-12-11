# Windows

> Platform support summary, including which claims are native and which are
> emulated: [`platforms.md`](platforms.md). Windows is a preview target.

Kode builds Windows executables through **MinGW-w64**, the same way Go and Zig
start: a C toolchain and linker, no Visual Studio project files.

## Status

| Step | macOS / Linux | Windows |
|---|---|---|
| Compile to an object | works | works (same LLVM backend) |
| Link | `cc` | `gcc` from MinGW-w64, with `-static` and the Windows system libraries |
| Run the result | works | expected to work; see "What is not tested" |
| Paths in diagnostics | `/` | `\` and `/` both accepted |

The linker settings live in `crates/kode-link/src/link.rs`
(`platform_args`), and the driver can be overridden:

```
KODE_CC=C:\msys64\mingw64\bin\gcc.exe kode build hello.kode
```

`kode doctor` prints which driver it will use and its version, so a broken
setup is visible before the first build.

## One command

On a fresh Windows machine, this installs Kode, LLVM (`clang`) and MinGW-w64
(`gcc`), points `KODE_CLANG` and `KODE_CC` at them, and verifies the result with
`kode doctor`:

```powershell
irm https://raw.githubusercontent.com/ecocee/Kode/main/setup.ps1 | iex
```

It uses winget, so Windows shows its normal permission prompt for the
machine-wide LLVM package. Pass `-SkipToolchain` to install only the compiler.

The LLVM package this installs is the **full** LLVM distribution (~356 MB
download, ~1–2 GB installed: Clang, LLDB, MLIR, Polly, BOLT, every target,
headers, tools). Kode uses only the IR parser, verifier, pass manager and
X86/AArch64 object emitter from it. A managed SDK that ships only those pieces
(~74 MB installed, ~28 MB compressed, no external LLVM) is implemented in
`tools/sdk/` and documented in `docs/guides/toolchain.md`. Its TLS runtime blocker
(`aws-lc`) was resolved in Phase 1 by switching `kode-rt` to `ring`; the only
remaining blocker is the Windows COFF sysroot pack for `lld-link`. See
`docs/audits/llvm-distribution-windows.md`.

## Setting up MinGW-w64 by hand

1. Install one of:
   - `winget install BrechtSanders.WinLibs.POSIX.UCRT` (standalone, no MSYS),
   - MSYS2, then `pacman -S mingw-w64-ucrt-x86_64-gcc`, or
   - the LLVM-MinGW release archive.
2. Put the folder that contains `gcc.exe` on `PATH`.
3. Use the GNU Rust toolchain too. The runtime library is linked by `gcc`, and an
   MSVC toolchain (`stable-x86_64-pc-windows-msvc`, the default on Windows)
   builds a runtime MinGW cannot link: it references MSVC-only symbols such as
   `__chkstk` and `__CxxFrameHandler3`.

   ```
   rustup toolchain install stable-x86_64-pc-windows-gnu
   rustup default stable-x86_64-pc-windows-gnu
   ```

4. Check: `gcc --version`, then `kode doctor`.

MSVC (`cl.exe`) is **not** supported: it needs a different object format setup
and a `.lib` runtime. The error message says so instead of failing with a linker
dump.

## Expected binary sizes

Sizes below are for `examples/basics/hello.kode` (`print("hello world")`), measured on
the host that built them. macOS numbers are from this repository's own
measurements; the Windows number is what a tester recorded on a Windows machine
with the MinGW toolchain Kode installs.

| Host | `kode build` (unstripped) | `kode build --release` (stripped) | Linking |
|---|---|---|---|
| macOS (arm64) | ~392 KB | ~302 KB | dynamic against `libSystem`, `-dead_strip` |
| Windows (x86_64) | ~6.86 MB | not yet measured | fully static (`-static`), MinGW runtime baked in |

Why the gap: macOS links dynamically against the system C library and strips
unused code; Windows links statically so the resulting `.exe` runs on a machine
with no MinGW DLLs. Two further factors on Windows:

- The runtime archive split (`core`/`net`) that keeps hello world small on
  macOS/Linux has **not** been verified on COFF. `build.rs` now attempts it
  with the LLVM tools (`llvm-ar`/`llvm-nm`) that ship with Clang, falling back
  to the whole archive on failure, but no Windows build has confirmed it works
  or measured its effect yet.
- MinGW objects are not as aggressively sectioned as the Mach-O ones, so
  `--gc-sections` reclaims less.

`--release` only strips symbols; it does not change which runtime objects are
linked, so it will not close the whole gap on its own. Closing it fully needs
the archive split to succeed on Windows (measured after the next Windows build)
and possibly compiling the runtime with `-ffunction-sections`.

Fully static linking is retained deliberately: a single `.exe` with no runtime
DLL dependency is the distribution promise documented in `docs/guides/install.md`.
Dynamic linking is not supported; override `KODE_CC` only changes the linker
driver, not the `-static` flag.

## What is not tested

- A `windows-latest` CI job exists (GNU toolchain + MinGW-w64) and runs the full
  suite, so the compiler and linker are exercised there. **That job has never
  been confirmed green**, and the linked binaries are still mostly not run on
  Windows by hand. Treat Windows as unverified until a green run is linked in
  `docs/operations/releasing.md`.
- Cross-compiling *to* Windows from macOS/Linux needs a MinGW-w64 cross
  toolchain (`x86_64-w64-mingw32-gcc`) and `KODE_CC` set to it. The runtime
  archive is built for the host, so a cross build is not wired up yet.
- Console colour: `kode` relies on the terminal reporting itself as a TTY;
  Windows Terminal does, older `cmd.exe` may not.
- Paths longer than 260 characters are not handled specially.

## Releases on Windows

The release workflow builds `kode-<tag>-windows-x86_64.tar.gz` on
`windows-latest` with the GNU toolchain and MinGW-w64, and publishes it beside
the Linux and macOS archives. The archive holds `kode.exe` plus README,
CHANGELOG and LICENSE at its root. It is a single statically linked MinGW-w64
binary needing no C runtime beside it.

Install it with the PowerShell installer, which verifies the release checksum,
unpacks with the `tar.exe` included in Windows 10 1803 and later, and adds the
program to the user `PATH`:

```powershell
irm https://raw.githubusercontent.com/ecocee/Kode/main/install.ps1 | iex
```

`-Version`, `-Update` and `-Uninstall` work as in `docs/guides/install.md`. The binary
is not code-signed, so SmartScreen may ask once.

**The published Windows artifact has not been run by hand on a Windows
machine.** It is produced and smoke-tested by CI on `windows-latest` (the
workflow runs `kode doctor`, `--version`, and a hello-world build before
packaging), but that is not the same as a person installing it from the release
and compiling a real program. Treat Windows as a preview until that check is
recorded here. `dist/` in the repository holds an old 0.3.0 build from before
this was automated; it is not a release artifact.
