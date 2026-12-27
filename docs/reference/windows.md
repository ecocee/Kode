# Windows

> Platform support summary, including which claims are native and which are
> emulated: [`platforms.md`](platforms.md). Windows x86-64 is supported via MinGW-w64.

Kode builds Windows executables through **MinGW-w64**, the same way Go and Zig
start: a C toolchain and linker, no Visual Studio project files.

## Status

| Step | macOS / Linux | Windows |
|---|---|---|
| Compile to an object | works | works (same LLVM backend) |
| Link | `cc` | `gcc` from MinGW-w64, driving LLVM's `ld.lld` when present, with `-static` and the Windows system libraries |
| Run the result | works | expected to work; see "What is not tested" |
| Paths in diagnostics | `/` | `\` and `/` both accepted |

The linker settings live in `crates/kode-link/src/link.rs`
(`platform_args`), and the driver can be overridden:

```bash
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

   ```bash
   rustup toolchain install stable-x86_64-pc-windows-gnu
   rustup default stable-x86_64-pc-windows-gnu
   ```

4. Check: `gcc --version`, then `kode doctor`.

MSVC (`cl.exe`) is **not** supported: it needs a different object format setup
and a `.lib` runtime. The error message says so instead of failing with a linker
dump.

### A space in the MinGW path

winget installs WinLibs under `%LOCALAPPDATA%`, so a Windows user name with a
space puts a space in GCC's own path. GCC does not quote one file it adds to
every link, and `ld` stops with `cannot find C:/Users/First`. `kode build` works
around this by passing GCC the short (8.3) form of that folder. It cannot on a
volume with short names turned off; install MinGW-w64 in a folder without a
space there, such as `C:\mingw64`.

Building Kode **from source** also links through that GCC, but cargo starts it,
not `kode`. Use a MinGW-w64 in a folder without a space, or pass the same option
yourself before running cargo:

```powershell
$lib = "<mingw64 folder>\x86_64-w64-mingw32\lib"
$short = (New-Object -ComObject Scripting.FileSystemObject).GetFolder($lib).ShortPath
$env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-C link-arg=-B$($short -replace '\\', '/')"
```

## Expected binary sizes

Sizes below are for `examples/basics/hello.kode` (`print("hello world")`), measured on
the host that built them. macOS numbers are from this repository's own
measurements; the Windows numbers were recorded on a Windows 11 machine (build
26300) with a release build of Kode from source, clang 23.1.7 and WinLibs
GCC 16.2.0.

| Host | `kode build` (unstripped) | `kode build --release` (stripped) | Linking |
|---|---|---|---|
| macOS (arm64) | ~392 KB | ~302 KB | dynamic against `libSystem`, `-dead_strip` |
| Windows (x86_64) | ~417 KB (416,768 bytes) | ~286 KB (286,208 bytes) | fully static (`-static`), MinGW runtime baked in |

Windows links statically, so the resulting `.exe` runs on a machine with no
MinGW DLLs. It stays small because (ADR 0068):

- `kode` links a runtime built without HTTP, TLS and PostgreSQL first, and the
  whole runtime only when the program needs it. A web program is ~887 KB.
- The link uses LLVM's `ld.lld` when it is beside `clang` or on `PATH`, which can
  drop every unused function. With GNU `ld` the same program is about 559 KB.
- Without `-g`, the debug information of Rust's own libraries is left out. A
  build without `--release` still has its symbol names.

A **debug** build of Kode embeds an unoptimized runtime, so its programs are
larger: about 1.3 MB for hello world with `--release`.

Fully static linking is retained deliberately: a single `.exe` with no runtime
DLL dependency is the distribution promise documented in `docs/guides/install.md`.
Dynamic linking is not supported; override `KODE_CC` only changes the linker
driver, not the `-static` flag.

## What is not tested

- A `windows-latest` CI job exists (GNU toolchain + MinGW-w64) and runs the full
  suite, so the compiler and linker are exercised there. The job runs on the latest release commit, but the linked binaries are still
  mostly not run on Windows by hand. A source build was: on 2026-12-23, on Windows 11 (build 26300), the full test
  suite passed with the leak checker on, and `kode doctor`, hello world, the tour, pipeline, ledger and web API
  examples, `kode test` (PowerShell 5.1 and `cmd.exe`) and paths with spaces and accented letters all worked. That
  run did not use the published release or the installers.
- Published installer runs: on 2026-12-23 (`Kode-Setup.exe`, version not recorded) and 2026-12-27 (`Kode 0.3.17`, `Kode-Setup.exe`), on Windows 11 x86-64 machines, `Kode-Setup.exe` installed Kode, `kode --version` and `kode doctor` passed, a hello build and run worked, and the 2026-12-27 run also verified uninstall and `PATH` cleanup. The PowerShell installers (`setup.ps1`, `install.ps1`), PowerShell 7, and paths > 260 characters remain unrecorded by hand.
- Cross-compiling *to* Windows from macOS/Linux needs a MinGW-w64 cross
  toolchain (`x86_64-w64-mingw32-gcc`) and `KODE_CC` set to it. The runtime
  archive is built for the host, so a cross build is not wired up yet.
- Console colour: `kode` relies on the terminal reporting itself as a TTY;
  Windows Terminal does, older `cmd.exe` may not.
- Paths longer than 260 characters are not handled specially.

## Recorded manual runs

| Date | OS | Version | Steps | Result |
|---|---|---|---|---|
| 2026-12-23 | Windows 11 x86-64 | release version not recorded | `Kode-Setup.exe` install, `kode doctor`, `kode build --release` and run hello | pass |
| 2026-12-27 | Windows 11 x86-64 | 0.3.17 | `Kode-Setup.exe` install, `kode --version`, `kode doctor`, build & run hello, uninstall + `PATH` cleanup | pass |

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

**The published Windows installer has been run by hand once.** On 2026-12-23, on
a Windows 11 machine, `Kode-Setup.exe` installed Kode from the release,
`kode doctor` passed, and building and running a hello program worked. The
artifact is also produced and smoke-tested by CI on `windows-latest` (the
workflow runs `kode doctor`, `--version`, and a hello-world build before
packaging). Uninstall, the PowerShell installers and the rest of the checklist
in this page are not recorded yet, though `Kode-Setup.exe` (`0.3.17`) install, build/run, and uninstall + `PATH` cleanup are verified. Release artifacts
live on GitHub Releases; `dist/` is ignored and is not a release artifact.

## Manual verification checklist

Run this on a real Windows 10 or 11 x86-64 machine (not a CI runner), ideally
one with no Kode, LLVM or MinGW installed. Use PowerShell unless a step says
`cmd.exe`. Record the results in the template at the end, including failures.

### 1. Install and uninstall

The two install routes use **different directories**, so test them one at a
time and uninstall before starting the next. `setup.ps1` keeps any `kode` it
already finds on `PATH` instead of installing one.

| Route | Install directory |
|---|---|
| `Kode-Setup.exe` | `%LOCALAPPDATA%\Programs\Kode` |
| `setup.ps1` / `install.ps1` | `%LOCALAPPDATA%\Kode` |

`Kode-Setup.exe`:

- [ ] Download it and `SHA256SUMS.txt` from the latest GitHub release; the value
      from `Get-FileHash .\Kode-Setup.exe` matches the manifest.
- [ ] Run it. Note whether SmartScreen prompts (the binary is not code-signed).
- [ ] Choose option 1. It finishes and reports `clang` and `gcc` configured. It
      can also say that they are configured but `kode doctor` did not pass; if so,
      run `kode doctor` in a new terminal and note which piece is missing.
- [ ] In a **new** terminal, `where.exe kode` points at the directory above, and
      `kode --version` and `kode doctor` succeed.
- [ ] Run it again and choose option 5 (uninstall). It asks for confirmation;
      answer `y`, and the directory is removed.
- [ ] Check what is left in the user `Path`, `KODE_CLANG` and `KODE_CC`. The
      installer's uninstall only deletes its directory, so remove these by hand
      before the next route and note what you found.

`setup.ps1`:

- [ ] `irm https://raw.githubusercontent.com/ecocee/Kode/main/setup.ps1 | iex`
      finishes with a passing `kode doctor`.
- [ ] In a **new** terminal, `where.exe kode`, `kode --version` and
      `kode doctor` succeed.

Keep this install for steps 2 to 4, then uninstall it:

- [ ] `& ([scriptblock]::Create((irm https://raw.githubusercontent.com/ecocee/Kode/main/install.ps1))) -Uninstall`
      removes `%LOCALAPPDATA%\Kode` and its `bin` entry in the user `Path`.
- [ ] `KODE_CLANG` and `KODE_CC` (set by `setup.ps1`) are still there; this
      uninstall does not remove them. LLVM and MinGW-w64 also stay installed.

### 2. Release build and binary size

The examples are not part of the release archive. Fetch the sources that match
the installed version (no `git` needed):

```powershell
$v = ((kode --version) -split ' ')[1]
irm "https://github.com/ecocee/Kode/archive/refs/tags/v$v.zip" -OutFile kode-src.zip
Expand-Archive kode-src.zip -DestinationPath .
cd "Kode-$v"
```

- [ ] `kode build --release examples/basics/hello.kode -o hello.exe` succeeds and
      `.\hello.exe` prints `hello world`.
- [ ] Record `(Get-Item .\hello.exe).Length` here and in
      [Expected binary sizes](#expected-binary-sizes).
- [ ] Compare it with the unstripped size from `kode build` (same command without
      `--release`, different `-o` name).
- [ ] Optional, needs a source checkout and the GNU Rust toolchain: run
      `cargo build --release` and note whether it warns
      `could not split the kode runtime`. A warning means the `core`/`net` split
      fell back to the whole archive. `kode doctor` does not show the difference.

### 3. Programs, leak check and tests

- [ ] `kode run examples/concurrency/pipeline.kode` prints results for jobs 1–9.
- [ ] `kode run examples/apps/ledger.kode -- examples/data/ledger.csv` ends with
      `balanced`.
- [ ] `kode run examples/web/api.kode -- 8080`, then in a second terminal
      `curl.exe -i http://localhost:8080/health` returns `200` and `ok`. Use
      `curl.exe`: in Windows PowerShell, `curl` is an alias for another command.
      Note any firewall prompt, then stop the server with Ctrl+C.
- [ ] Leak check: set `$env:KODE_LEAK_CHECK = "1"`, run the first two programs
      again, and confirm there is no `memory leak` message and `$LASTEXITCODE` is
      `0`. Then `Remove-Item Env:KODE_LEAK_CHECK`.
- [ ] Save the following as `check.kode` and run `kode test check.kode` in both
      Windows Terminal and `cmd.exe`. Both print `PASS adds` and then
      `1 passed, 0 failed`; note any difference in colour or characters.

```kode
test "adds" {
    assert(1 + 1 == 2)
}
```

### 4. Diagnostics and paths

Create `diag\bad.kode` containing the single line `x = 1 + true`.

- [ ] `kode check diag\bad.kode` reports `E0203` at line 1, column 5, underlining
      `1 + true`.
- [ ] `kode check diag/bad.kode` reports the same code, position and underline.
- [ ] `kode explain E0203` prints the explanation and examples.

### Result template

| Field | Result |
|---|---|
| Date and tester | |
| Windows edition and OS build (`winver`) | |
| PowerShell version (`$PSVersionTable.PSVersion`) | |
| `kode --version` | |
| `clang --version` | |
| `gcc --version` | |
| `hello.exe` size, `kode build` (bytes) | |
| `hello.exe` size, `--release` (bytes) | |
| Install and uninstall, `Kode-Setup.exe` | pass / fail: |
| Install and uninstall, PowerShell scripts | pass / fail: |
| Programs, leak check, `kode test` | pass / fail: |
| Diagnostics and paths | pass / fail: |
| Notes | |
