# Platforms

What Kode runs on, what each platform needs, and how each claim was checked.
`docs/reference/windows.md` has the Windows-specific setup; this page is the summary.

## Supported targets

| OS | Architecture | Status | How it was validated |
|---|---|---|---|
| macOS 14+ | arm64 | **supported** | native, macOS 27.2 arm64 (M-series), Apple clang 21.0.0 |
| Linux (glibc) | arm64 | **supported** | native, Docker on the same arm64 host, Debian clang 19.1.7 |
| Linux (glibc) | x86-64 | **supported** | native in CI (`test (linux-x86_64)`); by hand only **emulated** (Docker Desktop + Rosetta on arm64), Debian clang 19.1.7 |
| Windows | x86-64 | **supported** | CI builds, tests and publishes an archive + `Kode-Setup.exe`; a source build passed the full suite on Windows 11; `Kode-Setup.exe` (`0.3.17`) install, `kode doctor`, hello build/run, and uninstall + `PATH` cleanup passed on Windows 11, and real Windows CLI apps work (`0.3.17`). MinGW-w64 + LLD (`clang` + `gcc`) is required; MSVC is unsupported |
| WASI preview 1 | wasm32 | **preview** | `print("hello wasm")` built with clang + rust-lld and run under Node 24 WASI on macOS arm64; scalar printing and checked `int` arithmetic only (ADR 0064) |

"Emulated" means the compiler and every test ran inside a Linux x86-64 container
whose instructions are translated by Rosetta. It is not the same as a native
x86-64 machine: timing numbers from it are meaningless, and a green run there
does not prove a native run is green. The native x86-64 run is the CI job
`test (linux-x86_64)` (see [Continuous integration](#continuous-integration)).

## Cross-compilation

`kode target list` knows eight targets: `macos-aarch64` (native),
`macos-x86_64`, `linux-x86_64`, `linux-aarch64`, `linux-x86_64-musl`,
`linux-aarch64-musl`, `windows-x86_64` and `wasm32-wasi`. A foreign native one
builds once its runtime pack is installed, either shipped in the SDK or added
with `kode target add <name> --path <dir>`.

`wasm32-wasi` needs no pack: it uses the embedded shim in `tools/wasm/runtime.c`.
It needs `clang` with a wasm32 target and `wasm-ld` (or `rust-lld` from rustup),
overridable with `KODE_WASM_CC` and `KODE_WASM_LD`. Build with
`kode build --target wasm32-wasi prog.kode -o prog.wasm` and run the module with
a WASI preview 1 runtime (for example Node's `node:wasi`); `kode run` does not
execute wasm. Supported now: printing strings, `int`, `bool`, separators, and
checked `int` arithmetic. Collections, float printing, I/O and C FFI are
rejected at code generation with a diagnostic naming the runtime function.

| Target | Pack | Link and run |
|---|---|---|
| `linux-aarch64-musl` | shipped, `status = verified` | **yes** — static ELF built on macOS, executed in `alpine:3.20` (aarch64), `hello world`, exit 0, `GNU_STACK` RW |
| `linux-x86_64-musl` | shipped, `status = verified` | **yes** — static ELF, executed in `alpine:3.20` under `--platform linux/amd64`, exit 0 |
| `linux-x86_64`, `linux-aarch64` | built, `status = unverified` | no — glibc startup objects and `libc.a` are not redistributed here, so a pack has no sysroot to link against and the installer refuses it |
| `windows-x86_64` | built, `status = unverified` | no — see `docs/reference/windows.md` |
| `macos-x86_64` | none | no — not a released target |

A pack is a directory with `pack.toml`, `libkode_rt.a`, `sha256.archives` and,
for ELF targets, a `sysroot/` holding `crt1.o`, `crti.o`, `crtn.o`, `libc.a` and
`libunwind.a`. `status` is not a label anyone writes by hand: `tools/packs/build-packs.sh`
links the pack's whole archive against its own sysroot and only then writes
`verified`. `kode target add` and `tools/sdk/verify.sh` both refuse anything else,
so a target that has never linked cannot be installed or shipped.

For musl the sysroot is self-contained: rustc ships musl's `libc.a`, its startup
objects and `libunwind.a` in the target's `self-contained` directory, and the pack
build copies them in. Nothing is downloaded and no container is needed to link.

## Required tools

| Tool | Requirement | Override |
|---|---|---|
| Rust | 1.91 or newer (workspace `rust-version`), stable | — |
| clang | **15 or newer**, see `clang --version`; on Windows it must be able to emit `x86_64-w64-mingw32` objects (the official LLVM build can) | `KODE_CLANG`, then `CLANG`, then `clang` on `PATH` |
| C compiler / linker driver | `cc` (macOS Command Line Tools, gcc on Linux), MinGW-w64 `gcc` on Windows | `KODE_CC`, then `CC` |
| `strip` | optional; only `kode build --release` uses it on Unix | — |
| wasm linker | `wasm-ld` on `PATH` or `rust-lld` from rustup, only for `--target wasm32-wasi` | `KODE_WASM_LD` |

Those are the requirements of a **source checkout**, where `kode` shells out to
`clang` to lower IR and to the C compiler to link. A **managed installation**
(`docs/guides/toolchain.md`) bundles `kode-codegen` and `ld64.lld` and needs none of the
three; on macOS it still needs the machine's own SDK or command line tools, because
the `.tbd` stubs it links against are derived from that SDK on that machine.

## Debug information

`kode build -g` / `--debug` emits line tables (ADR 0063). Full file:line
runtime backtraces are supported on macOS (`.dSYM` + `atos`, needs `dsymutil`
at link time) and Linux (`addr2line`). On Windows the runtime prints raw
return addresses; decoded backtraces there are a documented limit. Default
builds have no debug sections and unchanged runtime error output.

## Runtime environment variables

| Variable | Effect | Default |
|---|---|---|
| `KODE_LEAK_CHECK` | count live objects, print strong-cycle hints on single-threaded exit, and exit 3 if any are left | off |
| `KODE_TASK_STACK_MB` | stack reserved for each `spawn` task, 1–1024 MiB; matches default OS thread stacks | 8 |
| `KODE_HTTP_WORKERS` | server worker threads | `max(4, cores)` |

`kode doctor` prints the resolved clang and linker driver with their versions.

## HTTP server capacity

`serve` and `serve_tls` share a fixed cap of **1,024 active connections per
process** and the same HTTP/1.1 limits: 8 KiB request line, 32 KiB headers, 100
headers, 8 MiB body and up to 10,000 requests per keep-alive connection.

- **Linux plaintext** uses the epoll event loop with `KODE_HTTP_WORKERS` worker
  threads.
- **TLS on every platform** and **plaintext on macOS/Windows** use one thread per
  connection, bounded by the same cap. A TLS handshake has a 5 s timeout.
- **Above the cap**, a plaintext connection receives `503 Service Unavailable`
  with `Connection: close`. A TLS connection is closed before the handshake,
  because a plaintext response would not be a valid TLS record.

The measurements behind this contract are in `benchmarks/http/report.md` and
ADR 0037. A TLS event loop is deferred until a measured workload needs more than
the cap.

### macOS

```bash
xcode-select --install          # clang, cc, strip
rustup toolchain install stable
cargo build --release -p kode-cli
```

Apple clang 15+ is supported; 21.0.0 is what the current numbers were measured
with. Homebrew's LLVM also works: `KODE_CLANG="$(brew --prefix llvm)/bin/clang"`.

### Linux

```bash
sudo apt-get install -y clang gcc libc6-dev    # Debian/Ubuntu
rustup toolchain install stable
cargo build --release -p kode-cli
```

Any distribution clang 15 or newer works; Debian's clang 19.1.7 is what CI
installs. `gcc` (or another `cc`) is needed for linking only.

### Windows

Windows is a supported target using MinGW-w64: the compiler builds and links through MinGW-w64, and
every release publishes a Windows archive. It has built, linked and run programs
on GitHub's `windows-latest` runner, and a source build has passed the full suite
on a user's Windows 11 machine. `Kode-Setup.exe` from the `0.3.17` release has
installed Kode, passed `kode doctor`, built and run a hello program, and
uninstalled cleanly with `PATH` cleanup by hand on Windows 11; the PowerShell
installers and the rest of the checklist have not been recorded yet, and the
standalone Windows SDK does not link with TLS yet (see `docs/guides/toolchain.md`).
Follow `docs/reference/windows.md`:

```powershell
winget install BrechtSanders.WinLibs.POSIX.UCRT   # gcc + linker
winget install LLVM.LLVM                          # clang 15+
rustup toolchain install stable-x86_64-pc-windows-gnu
rustup default stable-x86_64-pc-windows-gnu
cargo build --release -p kode-cli
```

The GNU Rust toolchain is required: the runtime archive is linked by gcc, and an
MSVC-built archive references symbols MinGW cannot resolve (`__chkstk`,
`__CxxFrameHandler3`).

## Continuous integration

`.github/workflows/ci.yml` runs on every push to `main` and every pull request.
A pull request builds the two x86-64 platforms; `main`, a manual run
(`workflow_dispatch`) and a pull request carrying the `full-ci` label add the
arm64 pair.

| Job | Runner | Actual architecture |
|---|---|---|
| `test (linux-x86_64)` | `ubuntu-24.04` | x86-64, native |
| `test (linux-aarch64)` | `ubuntu-24.04-arm` | arm64, native (`main` or `full-ci`) |
| `test (macos-aarch64)` | `macos-15` | arm64, native (`main` or `full-ci`) |
| `test (windows-x86_64)` | `windows-latest` | x86-64, native |

Each test job asserts `uname -m` matches the architecture it claims before
building, installs clang explicitly (apt on Linux, Chocolatey LLVM on Windows,
the system Command Line Tools on macOS after verifying they exist), reuses the
dependency build with `Swatinem/rust-cache`, and then runs the same gates in the
same order:

1. `cargo build -p kode-cli --bin kode` (clippy compiles every target anyway)
2. `cargo clippy --workspace --all-targets -- -D warnings` (the two x86-64 jobs;
   `cfg(windows)` code is the only platform-specific source)
3. `cargo test --workspace` with `KODE_LEAK_CHECK=1`, which already includes the
   conformance and `memory_safety` test targets
4. `kode fmt tests/run-pass tests/std std examples --check` (Linux x86-64 only)

The release binary and the ELF link checks are their own job on Linux x86-64 —
`cargo build --release -p kode-cli`, the third-party notices, a hello world built
and run with it, the archive split (`ar`, `nm`, `strip`), the TLS selection and a
request against a plaintext HTTP server. They used to run inside every platform
of the matrix, where three of them rebuilt the whole workspace to test a linker
that only differs on Linux.

The file-only checks share one job: the measured block in `docs/STATUS.md`, the
site status snapshot, the benchmark report header, the relative links and
`cargo fmt --all --check`.

There is no skip list and no `continue-on-error`: a failing platform is a red
build. The one environmental constraint is `ubuntu-24.04-arm`, which GitHub only
offers to public repositories; in a private fork that job will not start, and the
arm64 Linux gate has to run on a self-hosted arm64 runner instead.

## Known limitations

- **Windows** failed its first CI runs (November 2026) on four issues, all fixed:
  `-fPIC` was passed to MSVC-target clang, the compiler used the 1 MB Windows
  main-thread stack and crashed on deeply nested source instead of reporting
  E0118, objects were emitted for the MSVC ABI while MinGW links them, and the
  LSP end-to-end test interpolated a `C:\...` path into hand-built JSON, so the
  `didOpen` request was unparseable and the server (correctly) published no
  diagnostics. Clang now targets `x86_64-w64-mingw32`, every command runs on a
  64 MB thread, and the harness sends a `/`-separated URI. The job is green on the latest release commit, and published `Kode-Setup.exe` (`0.3.17`) install, build/run, and uninstall + `PATH` cleanup are verified on Windows 11 (MinGW-w64).
- **Linux x86-64** is validated natively by the CI job `test (linux-x86_64)`.
  The by-hand checks on the development machine ran under Rosetta emulation, so
  local timings from them mean nothing; see above.
- `exec` and the compiler's own clang/linker calls force the fork/exec path so a
  failed `exec` is reported as an error. On Windows there is no fork; `std`'s
  normal error reporting applies.
- Signals: a program killed by a signal reports `code = -1` from `exec`.
- `kode build` writes the `.ll` and object files next to the output, so the
  output directory must be writable even for `kode run` (which uses a temporary
  directory).
- Old clang versions (14 and older) are untested and may reject the generated IR.
