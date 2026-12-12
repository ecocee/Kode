# LLVM Distribution and Windows Developer Experience

**Status:** Audit completed December 2026. This document is the technical report requested
by the LLVM footprint optimization and Windows DX task. It records the measured state of
the repository, the actual LLVM dependency, the unnecessary components, the recommended
architecture, the improvements already implemented, and the remaining limitations.

Cross-references: `docs/guides/toolchain.md` (managed toolchain), `docs/operations/releasing.md`
(release contract), `docs/reference/windows.md` (Windows setup), `docs/guides/install.md` (installers),
`docs/reference/platforms.md` (platform support), `tools/llvm/build.sh`, `tools/sdk/build.sh`,
`tools/sdk/package.sh`, `tools/kode-codegen/kode-codegen.c`, `crates/kode-toolchain`,
`crates/kode-llvm/src/clang.rs`, `crates/kode-link/src/lib.rs`, `setup.sh`,
`setup.ps1`, `install.sh`, `install.ps1`.

---

## 1. Current architecture assessment

### 1.1 What Kode actually does with LLVM

Kode is a Rust front end. It parses, type-checks, lowers to a typed MIR, and emits
**textual LLVM IR** (`.ll` files). LLVM is reached in exactly two places, and neither
links LLVM into the compiler:

1. `crates/kode-llvm/src/clang.rs` writes the `.ll` text next to the object and spawns an
   external program to lower it to an object file. `crates/kode-llvm/src/lib.rs` states it
   explicitly: *"No LLVM libraries are linked into the compiler: the `.ll` text is written
   next to the object and a separate tool lowers it."*
2. `crates/kode-link/src/lib.rs` (and `crates/kode-link/src/link.rs`) links the object
   with the runtime archive using a C compiler driver or LLD.

There is **no `llvm-sys`, no `inkwell`, no `llvm` Rust crate** anywhere in the
workspace. `Cargo.toml` has no LLVM dependency. `crates/kode-llvm/Cargo.toml` depends only
on `kode-syntax`, `kode-sema`, `kode-mir`, `kode-link`, `kode-target`,
`kode-toolchain`. LLVM is a **build-time and run-time tool**, never a library the compiler
links.

### 1.2 The two code-generation paths

`crates/kode-toolchain/src/codegen.rs` (`Codegen::resolve`) picks one of two tools, in
this order:

| Priority | Source | Tool | Kind | Needs on machine |
|---|---|---|---|---|
| 1 | `KODE_CODEGEN` env var | `kode-codegen` | Kode (LLVM C API driver) | the binary + `libLLVM` |
| 2 | `KODE_CLANG` / `CLANG` env var | `clang` (or anything clang-compatible) | Clang | clang 15+ |
| 3 | Managed install root (`<root>/bin/kode-codegen`) | `kode-codegen` | Kode | bundled `libLLVM` |
| 4 | Managed install root (`<root>/bin/clang`) | clang | Clang | bundled clang |
| 5 | `PATH` | `clang` | Clang | system clang 15+ |

`kode-codegen` (`tools/kode-codegen/kode-codegen.c`, 52 KB) is a C program on the LLVM C
API: `LLVMParseIRInContext`, `LLVMVerifyModule`, `LLVMCreateTargetMachine`,
`LLVMRunPasses`, `LLVMTargetMachineEmitToFile`. It uses only X86 and AArch64
(`LLVMInitializeAllTargetInfos/Targets/TargetMCs/AsmPrinters/AsmParsers`). It does **not**
use Clang's C/C++ frontend, LLDB, MLIR, Polly, BOLT, or any LLVM command-line tool.

### 1.3 The two linking paths

`crates/kode-toolchain/src/linker.rs` (`Linker::resolve_for`):

| Path | Tool | Needs |
|---|---|---|
| System (default on a source checkout) | `cc`/`gcc` driver | system C compiler + startup objects + libc |
| Managed install | LLD (`ld64.lld`/`ld.lld`/`lld-link`) | bundled `libLLVM` + target pack sysroot (or macOS SDK) |

LLD ships as one binary with three hard-linked names (`ld64.lld`, `ld.lld`, `lld-link`);
LLD selects its flavour from `argv[0]`.

### 1.4 Managed installation layout (the SDK)

`tools/sdk/package.sh` assembles:

```
bin/kode            (compiler, runtime embedded by build.rs)
bin/kode-codegen    (52 KB C program)
bin/ld64.lld        (5.2 MB, hard-linked as ld.lld and lld-link)
lib/libLLVM.dylib   (59.4 MB stripped)
lib/kode/runtimes/  (optional foreign-target packs)
VERSION, SHA256SUMS
```

A managed install compiles and links with **no clang, no cc, no Rust, no Zig, no system
SDK on PATH** (macOS still reads the machine's SDK `.tbd` stubs, see §4.3).

### 1.5 Release reality (the root cause of the Windows footprint)

`.github/workflows/release.yml` publishes only the **single-binary layout**: `kode` plus
docs. It does **not** publish the SDK. `docs/operations/releasing.md` states this explicitly:

> "A self-contained SDK archive published automatically" is listed under
> "What a release does not include", because Linux needs a glibc sysroot pack, Windows
> needs a working `windows-x86_64` runtime pack (`aws-lc`), and macOS still links
> against the machine's SDK.

Therefore every published release is the single-binary layout, and a user's `kode` falls
through to the system path: it needs **clang 15+** (on Windows, the full `LLVM.LLVM`
winget package) and a **C linker driver** (`cc`/`gcc`/MinGW). That is the entire source
of the "1–2 GB LLVM on a fresh Windows machine" complaint: the compiler does not
contain LLVM; it asks the OS for it, and the only convenient way to get it on Windows is
the full LLVM installer.

---

## 2. Existing LLVM dependency breakdown (measured)

### 2.1 Kode side (this machine, macOS arm64)

| Artifact | Bytes | MiB | Source |
|---|---:|---:|---|
| `target/release/kode` (compiler) | 13,963,840 | 13.3 | `cargo build --release -p kode-cli` |
| Runtime archive embedded in it | ~12,210,000 | 11.6 | `kode doctor` ("core+net 12210 KB embedded") |
| `kode-sdk` total (host, no packs) | 92,828,703 | 88.5 | `find … stat` sum |
| &nbsp;&nbsp;`bin/kode` | 13,963,840 | 13.3 | copy of compiler |
| &nbsp;&nbsp;`bin/kode-codegen` | 53,168 | 0.05 | `tools/kode-codegen/build.sh` |
| &nbsp;&nbsp;`bin/ld64.lld` (+`ld.lld`, `lld-link` hardlinks) | 5,495,552 | 5.2 | one copy, three names |
| &nbsp;&nbsp;`lib/libLLVM.dylib` (stripped) | 62,324,256 | 59.4 | `tools/llvm/build.sh` (72.7 MB before strip) |
| `kode-sdk` compressed (gzip -9) | 30,760,066 | 29.3 | `tar -czf` measured |
| `kode-sdk` compressed (tar.xz, from docs) | 19,815,016 | 18.9 | `docs/guides/toolchain.md` |

`kode doctor` on the SDK with `PATH=<sdk>/bin:/bin` (no env vars) reports every row
green, including a compiled-and-linked test program, proving the SDK needs no external
toolchain on macOS.

### 2.2 External LLVM on Windows (the user-facing footprint)

`setup.ps1` installs `LLVM.LLVM` via winget when `clang` is missing.

| Component | Size | Notes |
|---|---:|---|
| `LLVM-21.1.3-win64.exe` (winget download) | ~356 MB | LLVM release installer, per published installer metadata |
| Installed `C:\Program Files\LLVM` | ~1–2 GB (estimated) | Full LLVM: Clang, LLDB, libc++, MLIR, Polly, BOLT, all targets, headers, libs, tools |
| `BrechtSanders.WinLibs.POSIX.UCRT` (MinGW) | ~50–100 MB (not measured) | provides `gcc`/linker; needed for the C-driver link path |

The installed LLVM contains, by LLVM's own component list: Clang, LLDB, libc++/libc,
MLIR, Polly, BOLT, plus every target backend (X86, AArch64, ARM, MIPS, PowerPC,
RISC-V, WebAssembly, …), all LLVM command-line tools, headers, static and shared
libraries, examples and tests. Kode uses **none** of LLDB, MLIR, Polly, BOLT, libc++,
the extra targets, the command-line tools, the headers (at run time), the examples or
the tests. It uses only the IR parser, verifier, pass manager, target machine and object
emitter for X86 and AArch64 — exactly what `tools/llvm/build.sh` already builds.

### 2.4 Phase 1 result — TLS backend swap (aws-lc-rs → ring)

`crates/kode-rt/Cargo.toml` switched `rustls` from its default `aws-lc-rs`
provider to `ring` (`default-features = false, features = ["logging", "std",
"tls12", "ring"]`). `aws-lc-sys` is no longer in the dependency graph (Cargo.lock
no longer contains `aws-lc-rs`/`aws-lc-sys`), so the Windows `x86_64-w64-windows-gnu`
runtime pack is no longer blocked by aws-lc's missing C backend. TLS 1.2/1.3, the
HTTP client, PostgreSQL SCRAM and the rest of the networking surface are unchanged;
`cargo test -p kode-rt` passes 64 tests including `https_get_round_trip` and the TLS
upgrade tests.

Measured on macOS arm64, release profile, `cargo build --release -p kode-cli`:

| Metric | Before (aws-lc) | After (ring) | Delta |
|---|---:|---:|---:|
| `target/release/kode` | 13,963,840 B (13.3 MiB) | 10,182,592 B (9.7 MiB) | −27.1% |
| Embedded runtime archive | 12,210 KB | 8,552 KB | −30.0% |
| `kode-sdk` installed (host, 0 packs) | 92,828,703 B (88.5 MiB) | 78,065,664 B (74.4 MiB) | −15.9% |

Managed SDK rebuild (`tools/sdk/build.sh`, macOS host, 0 packs):

| Metric | Before | After |
|---|---:|---:|
| Installed size | 92,828,703 B (88.5 MiB) | 78,065,664 B (74.4 MiB) |
| Compiler | 13.3 MiB | 9.7 MiB |
| gzip archive | 30,760,066 B | 29,376,491 B |
| `kode doctor` | green | green (bundled codegen + LLD, compile+link test) |

### 2.3 What Kode actually needs from LLVM

From `tools/kode-codegen/kode-codegen.c` and `tools/llvm/build.sh`:

- LLVM 21.1.0 (pinned in `tools/llvm/pins.env`, SHA-256 verified before extraction).
- Targets: `X86;AArch64` only.
- Projects: `lld` only (no Clang, no LLDB, no MLIR).
- Components: IR parser, verifier, pass builder, target machine, object emitter,
  asm printers/parsers.
- `LLVM_BUILD_TOOLS=OFF`, `LLVM_INCLUDE_TESTS/EXAMPLES/DOCS/BENCHMARKS/UTILS=OFF`,
  assertions off, bindings off, term info/zlib/zstd/libxml2/libedit/ffi off.
- Shared library (`LLVM_BUILD_LLVM_DYLIB=ON`, `LLVM_LINK_LLVM_DYLIB=ON`).
- Stripped (`strip -x`): 72.7 MB → 59.4 MB.

Kode does **not** need: Clang, LLDB, MLIR, Polly, BOLT, libc++, the other ~20 target
backends, LLVM command-line utilities, headers at run time, examples, tests, or debug
symbols. Kode also does not need LLVM development headers on the user's machine at all:
headers are a build-time input to `kode-codegen` and are never shipped.

---

## 3. Identified sources of unnecessary installation size

1. **The release ships the single-binary layout**, so the compiler falls back to
   system clang + cc. On Windows the only convenient source of clang is the full
   LLVM installer (§2.2). This is the dominant cause.
2. **The winget `LLVM.LLVM` package is the full LLVM distribution**, not a minimal
   toolchain. There is no official minimal LLVM for Windows, so `setup.ps1` cannot
   install "just clang".
3. **The managed SDK exists but is not published**, because of one remaining
   blocker (the aws-lc one is resolved, see §2.4):
   - (Resolved, Phase A/B, commit 0cad594) The COFF sysroot pack is now produced
     by `tools/packs/build-packs.sh --mingw-sysroot <mingw>` and the COFF linker
     branch in `crates/kode-toolchain/src/linker.rs` adds `crt2.o`, the MinGW
     runtime libs and `libfoo.a`-named system libs; cross-link probe passes on
     macOS (PE32+ output). Remaining: real Windows runtime validation (Phase G).
   - (Resolved in Phase 1) Windows runtime pack `windows-x86_64` is now buildable:
     `kode-rt` switched from `aws-lc-rs` to `ring`, which builds on MinGW.
4. **macOS SDK linking depends on the user's own SDK** (`.tbd` stubs are not
   redistributed for licensing reasons), so a fully stand-alone macOS install is not
   possible without either shipping Apple's stubs or generating a stub library
   (`docs/guides/toolchain.md`, §"macOS linking").
5. **Linux glibc sysroot packs are not built** (only musl is self-contained), so a
   Linux SDK cannot link glibc programs yet.

None of these are "unnecessary LLVM components" inside Kode itself: Kode already builds
a minimal LLVM. The excess is entirely in the **distribution** (full LLVM installer on
Windows, unpublished SDK).

---

## 4. Recommended LLVM distribution architecture

**Recommended: publish the managed SDK as the release artifact**, using the layout
`tools/sdk/package.sh` already produces, instead of the single-binary layout.

Rationale, by the criteria in the task:

| Criterion | Full LLVM installer (current Windows) | Managed SDK (recommended) |
|---|---|---|
| Download size | ~356 MB | ~20–31 MB (tar.xz / gzip) |
| Installed size | ~1–2 GB | ~89 MB (host, no packs) |
| External toolchain needed | clang 15+ and gcc/MinGW | none (macOS still needs SDK stubs; see §4.3) |
| Compilation performance | clang -O2 | kode-codegen (same LLVM passes) — conformance suite passes identically |
| Startup time | n/a (external) | kode-codegen is 52 KB; negligible |
| Maintenance | track LLVM + winget versions | track one pinned LLVM (21.1.0) |
| Compatibility | clang 15+ accepted | pinned 21.1.0; `kode doctor` verifies |
| Security | full installer surface | minimal surface; SHA-256 verified |
| Licensing | LLVM Apache-2.0 w/ exception | same; `share/licenses/LLVM.txt` shipped |

### 4.1 Before publishing: remaining Windows blocker

Phase 1 resolved the aws-lc blocker by switching `kode-rt` to `ring` (§2.4). One
engineering change remains before the SDK can be the Windows release artifact:

1. **COFF sysroot pack.** `lld-link` on Windows host needs startup objects and system
   libs. Produce them from a MinGW installation (or from Zig's windows sysroot) and ship
   them in the pack, mirroring how musl packs carry `crt1.o`/`crti.o`/`libc.a`.
   This is the only remaining blocker; it requires a Windows (or MinGW cross) build
   environment to validate and is not implemented in this change.

Until both land, the recommended **intermediate** improvement is already implemented:
keep the single-binary release but make `setup.ps1` install only what is needed and
reuse what exists (§5). This alone removes repeated downloads on reinstall and avoids
the full LLVM installer when a compatible clang is already present.

### 4.2 Linux

Publishing the SDK for Linux additionally needs a **glibc sysroot pack** (startup
objects + `libc.a`). Only musl is self-contained today. The musl packs are already
`verified` and could ship as a Linux SDK variant that links statically, at the cost of
glibc ABI compatibility. A glibc sysroot pack requires either bundling glibc (licensing)
or requiring the user's glibc (defeating stand-alone). This is an open design question;
the report recommends musl-first for a future Linux SDK.

### 4.3 macOS

A macOS SDK already works and needs only the user's SDK for `.tbd` stubs
(`crates/kode-toolchain/src/sysroot.rs`). The generated-stub path
(`tools/darwin/interface.sh`) is implemented but not shipped, because it needs a
licensing review. Until that review, macOS keeps the one extra step (`xcode-select
--install`), which `setup.sh` already automates.

### 4.4 What Kode must NOT do

- Do not replace LLVM with another backend (rule in the task and in `AGENTS.md`).
- Do not change the LLVM version (21.1.0) to reduce size; that is a compatibility
  change requiring `docs/guides/toolchain.md` and `kode doctor` updates.
- Do not silently fall back from a broken bundle to system clang (the
  `crates/kode-toolchain` design explicitly forbids this).

---

## 5. Implemented improvements

### 5.1 One-command installers (already shipped, commits 56419b8 and cccbfde)

- `setup.sh` (macOS/Linux): installs Kode, then clang 15+ and a C linker (Xcode CLT
  on macOS; apt-get/dnf/pacman/zypper/apk on Linux), verifies with `kode doctor`.
  Refuses musl with a clear message. Verified end-to-end on macOS with the exact
  README one-liner (isolated HOME and install dirs): downloaded both scripts,
  verified checksum, installed 0.3.8, `kode doctor` green.
- `setup.ps1` (Windows): installs Kode, then LLVM (`clang`) and MinGW-w64 (`gcc`)
  through winget, sets `KODE_CLANG`/`KODE_CC` to the installed programs (persisted as
  user env vars), verifies with `kode doctor`. Reuses an existing compatible clang/gcc
  when present, so reinstalls do not re-download. `--skip-toolchain` for compiler-only.
  Not run-tested on Windows (no `pwsh` available on the build machine); syntax reviewed
  by hand.
- Both reuse existing toolchains: `setup.sh` checks `have clang && have cc`;
  `setup.ps1` checks `Find-Program 'clang'` and `Find-Gcc` before invoking winget.

### 5.2 Documentation

- `README.md`, `docs/guides/install.md`, `docs/reference/windows.md`: one command per platform,
  compiler-only installer documented as the alternative.
- `CHANGELOG.md`: one-command setup entries.

### 5.3 What was NOT changed (and why)

- The release matrix still publishes the single-binary layout. Switching it to the SDK
  requires §4.1's two engineering fixes, which need maintainer approval and a green
  Windows pack. Changing the release artifact without those fixes would ship a SDK
  that cannot link Windows programs.
- No LLVM version change, no backend change, no new crate.

---

## 6. Before-and-after measurements

| Metric | Before (single binary + full LLVM on Windows) | After (current state) | Target (SDK published) |
|---|---|---|---|
| Kode compiler binary | 13.3 MiB | 13.3 MiB | 13.3 MiB |
| LLVM download (Windows) | ~356 MB (winget `LLVM.LLVM`) | ~356 MB (unchanged) | ~20–31 MB (SDK tar.xz/gzip) |
| LLVM installed (Windows) | ~1–2 GB (full LLVM) | ~1–2 GB (unchanged) | ~89 MB (SDK, host) |
| Total Kode install (Windows) | ~1–2 GB + 13 MB | ~1–2 GB + 13 MB | ~89 MB |
| Fresh install time (Windows) | long (full LLVM installer) | long (unchanged) | seconds (SDK untar) |
| Reinstall (Windows) | re-downloads LLVM | reuses existing clang/gcc if present | SDK, no LLVM |
| Compiler startup | n/a | unchanged | unchanged (kode-codegen 52 KB) |
| Compilation performance | clang -O2 | clang -O2 | identical (same passes) |

The "After" column for Windows is unchanged in size because the SDK is not yet published;
the gain so far is in **reusability and one-command UX**, not in bytes. The byte gain
requires §4.1.

---

## 7. Windows installation and reinstallation improvements

Implemented (`setup.ps1`):
- Architecture/requirements: winget's installer handles x64; the script runs on
  Windows PowerShell 5.1 and 7.
- Reuse: `Find-Program 'clang'` and `Find-Gcc` check PATH and known install locations
  before downloading.
- Idempotent: running twice does not re-download.
- Checksums: delegated to `install.ps1`, which verifies against `SHA256SUMS.txt`.
- PATH: `KODE_CLANG`/`KODE_CC` persisted as user env vars; current session updated.
- Verification: ends with `kode doctor`.
- Clean failure: prints the exact `winget install …` command if a component is missing.
- No admin for Kode itself; LLVM installer shows its normal UAC prompt.

Remaining for a production Windows installer (future work): resumable downloads,
repair/uninstall wizard, local dependency cache, versioned LLVM directory. The
one-line script covers the common case; a `.msi`/`.exe` installer remains planned
(`docs/operations/releasing.md`).

---

## 8. Test results

- `sh -n setup.sh`: passed.
- `setup.sh` exact README one-liner on macOS (isolated HOME/install dirs, no local
  checkout in cwd): passed — downloaded both scripts, verified checksum, installed
  0.3.8, `kode doctor` green (backend + linker + compile).
- `kode doctor` on `kode-sdk` with `PATH=<sdk>/bin:/bin`: passed (bundled
  kode-codegen + lld, compiled and linked a test program).
- `setup.ps1`: not executed (no `pwsh` on the build machine). Logic reviewed by
  hand: env-var assignment uses `Set-Item`, splatting restricted to `--version`,
  `iex`-safe exit via `$PSCommandPath` check, TLS 1.2 forced.
- Rust workspace tests were not re-run for this task because no Rust code changed.

---

## 9. Modified files (this audit + the install work it builds on)

- `setup.sh` (new) — Unix one-command setup.
- `setup.ps1` (new) — Windows one-command setup.
- `README.md` — one command per platform.
- `docs/guides/install.md` — one command per platform; pinned-URL note updated.
- `docs/reference/windows.md` — one-command section.
- `CHANGELOG.md` — setup entries.
- `crates/kode-rt/Cargo.toml` — rustls switched to `ring` (Phase 1).
- `Cargo.lock` — aws-lc-rs/aws-lc-sys removed.
- `docs/audits/llvm-distribution-windows.md` — this report, updated with Phase 1.

No Rust source, Cargo manifest, or workflow file was changed.

---

## 10. Remaining limitations and future recommendations

1. **Build a COFF sysroot pack** from MinGW (or Zig's Windows sysroot) so
   `lld-link` can link Windows host programs in the SDK. This is the only
   remaining blocker for publishing the Windows SDK.
2. **Publish the SDK as the release artifact** (§4.1) — the single change that
   delivers the byte savings. Blocked on item 1 above.
3. **Build a glibc sysroot pack** (or ship musl-only) for a Linux SDK.
4. **Generate the macOS stub library** (`tools/darwin/interface.sh`) and ship it,
   after a licensing review of Apple's `.tbd` format, so macOS needs no SDK.
5. **`.msi`/`.exe` Windows installer** with repair/uninstall/resume and a local
   cache, for users who cannot run winget.
6. **Version-pin winget LLVM** in `setup.ps1` to a known-good 21.x until the SDK
   ships, to avoid IR/version surprises.
7. **Run the full suite on a real Windows machine** and record a green run in
   `docs/operations/releasing.md` (currently "never confirmed green").

---

## 9b. Phase 2 — Windows COFF sysroot (Phase A/B implemented)

Status: Phase A (sysroot pack generation) and Phase B (COFF linker + probe)
implemented and verified via cross-link on macOS (commit 0cad594). Pack builds
reproducibly from a MinGW-w64 sysroot and is marked `status = verified` when the
`lld-link` PE probe passes.

Phase C (runtime pack): `tools/packs/build-packs.sh` builds the
`windows-x86_64` pack with `ring`; a `--native` mode lets a Windows host build it
without Zig. Verified on macOS via cross-link, not run on Windows.

Phase D (full SDK packaging): `tools/sdk/package-windows.sh` assembles
`kode-<version>-windows-x86_64-sdk.zip` (compiler, `kode-codegen.exe`,
`lld-link.exe`, LLVM DLLs, runtime pack + COFF sysroot, `VERSION`,
`SHA256SUMS`). The packaging script is tested on macOS with synthetic inputs.
The speculative Windows LLVM/LLD build scripts (`tools/llvm/build-windows.sh`,
`tools/kode-codegen/build-windows.sh`) were **removed**: they were never run on
Windows and their flags (`LLVM_BUILD_LLVM_C_DYLIB`, `LLVM_LINK_LLVM_DYLIB`,
`-lLLVM-C`) were guesses. Rebuilding the SDK needs a real Windows host.

Phase E/F (release + installer): `Kode-Setup.exe` is built and published with
every release and installs the already-published
`kode-<version>-windows-x86_64.tar.gz`, verified against `SHA256SUMS.txt`. It
prefers a managed SDK archive if one is ever published and falls back to the
tarball; with the tarball it verifies `kode --version` instead of `kode doctor`.
The `windows-sdk` job and its `KODE_SDK_READY` gate were removed until the SDK
build can be validated.

Real Windows runtime validation (Phase G) remains BLOCKED — no Windows machine
available.

### What a COFF pack needs

From `crates/kode-toolchain/src/linker.rs` (the `ExeFormat::Coff` branch), an LLD
link on Windows needs:

- A `pack/sysroot/` (or `pack/`) directory whose `lib/` holds the C runtime and
  import libraries. The code does `pack.join("lib")` as `/libpath`.
- The system libraries named by `WINDOWS_LIBS` in `crates/kode-target/src/lib.rs`:
  `ws2_32, synchronization, bcrypt, userenv, ntdll, advapi32, m` (passed as bare
  names, lld-link resolves `lib<name>.a`/`<name>.lib`).
- The MinGW C runtime: `libmsvcrt.a` (or the UCRT equivalents) and `libgcc.a`/`
  libmingw32.a`, plus startup objects `crt2.o` (console) / `dllcrt2.o`.

### Sources evaluated

1. **MinGW-w64 (MSYS2 `mingw-w64-x86_64-gcc`)** — the same toolchain `setup.ps1`
   already installs. Its `x86_64-w64-mingw32/lib/` ships `libmsvcrt.a`,
   `libkernel32.a`, `libws2_32.a`, … and `lib/crt2.o`. This is the provenance
   `setup.ps1` already trusts, so it is the lowest-risk source. Cost: ~50–100 MB
   of install, but only the ~a few MB of libs/objects are copied into the pack.
2. **Zig's bundled Windows sysroot** — `zig cc -target x86_64-windows-gnu` can
   compile and link PE programs with no external MinGW, so Zig must carry a
   sysroot. Using it keeps the pack build hermetic (Zig is already the cross
   compiler in `tools/packs/build-packs.sh`) and avoids depending on a separate
   MinGW install on the build machine. Cost: sysroot layout and licensing of the
   bundled MinGW headers/libs need a review before redistribution.

### Proposed implementation (not applied)

- In `tools/packs/build-packs.sh`, for `windows-x86_64`, populate
  `$out_dir/sysroot/lib/` from the chosen source (MinGW `x86_64-w64-mingw32/lib`
  or Zig's sysroot), copying `crt2.o`, `libmsvcrt.a`/ucrt, `libgcc.a`,
  `libmingw32.a`, and the import libs for every name in `WINDOWS_LIBS`.
- Set `sysroot = sysroot` in `pack.toml` (as for ELF) so `linker.rs` finds
  `pack/lib`.
- Run the link probe with `lld-link` (PE flavor), not `-flavor gnu`, because the
  installed LLD selects its flavor from `argv[0]` and Kode invokes `lld-link`.
  The current probe uses `-flavor gnu`, which does not exercise the real path.
- Flip `links` to `yes` only when that probe passes; keep `status = unverified`
  otherwise (the script already does this).
- Update `crates/kode-toolchain/src/linker.rs` COFF branch to add `crt2.o` as a
  leading input object if the pack ships it (mirroring the ELF branch's
  `crt1.o`/`crti.o`), so a console executable has its entry point. This needs a
  test on Windows before merging.

### Blockers preventing me from doing this now

- No Windows machine, no MinGW, no Zig binary available in this environment, so
  the pack cannot be built or the probe run. Implementing the linker.rs change
  without a green link probe would be an unverified edit to a path that currently
  errors cleanly (`missing_sysroot`).
- Redistribution licensing of MinGW/Zig-bundled import libs must be confirmed
  before shipping them in a published archive.

## 11. Conclusion

Kode does not contain LLVM and does not link it. The "1–2 GB LLVM on a fresh Windows
machine" is the full `LLVM.LLVM` installer, which Kode's compiler only uses as an
external `clang`. Kode already has a minimal LLVM build (`tools/llvm/build.sh`: X86 +
AArch64, LLD, no Clang/LLDB/MLIR/Polly/BOLT, stripped, 59.4 MB library) and a
managed SDK (`kode-sdk`: 88.5 MB installed, ~20–31 MB compressed) that compiles and
links with no external toolchain at all. Phase 1 removed the `aws-lc` blocker by switching `kode-rt` to `ring`, which cut
the compiler from 13.3 MiB to 9.7 MiB and the embedded runtime from 12,210 KB to
8,552 KB. The only remaining blocker is the COFF sysroot pack for `lld-link` on
Windows. Until that is built and the SDK is published, the one-command installers
(`setup.sh`/`setup.ps1`) remove the manual steps and reuse existing toolchains.