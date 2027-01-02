# Native toolchain

Kode can be installed as a native toolchain that compiles Kode programs with LLVM
and LLD and nothing else. This page records what is in it, how it is built and how
it is validated, so the rest of the docs never describe the old Clang path as if it
were the only one.

## The idea

A managed installation has four pieces.

| Piece | What it does |
|---|---|
| `bin/kode` | the compiler. The host runtime is embedded in it by `build.rs`, so a user's program links the same runtime the compiler runs. |
| `bin/kode-codegen` | the LLVM C API code generator that turns Kode's textual IR into an object file. 52 KB, written in C. |
| `bin/ld64.lld` | LLD 21.1.0, the linker. One binary with three names: the same bytes are hard-linked as `ld.lld` and `lld-link`, and LLD picks its flavour from the name it runs under. An ELF build must be given `ld.lld`; handing it `ld64.lld` fails with `unknown file type`. |
| `lib/libLLVM.dylib` | the shared LLVM library both `kode-codegen` and `ld64.lld` link against. |
| Packs, in `lib/kode/runtimes/<target>/` | optional targets, installed by `kode target add`, built cross with Zig. |

A build from this directory runs with no `cc`, no `clang`, no LLVM tool binary, no
Rust, no Zig and no system SDK on PATH. The `PATH` proof is in `kode doctor` and
in `tools/README.md`: `env -i PATH=$out/bin:/bin kode doctor` reports every row
green and names the origin of each tool. A managed install has four pieces (the compiler,
the code generator, the linker and the shared library) plus optional packs in
`lib/kode/runtimes/<target>/`; it no longer ships a second copy of the host runtime
because that runtime is embedded in the compiler by `build.rs`.

## Why no Clang

Clang is not in the toolchain because it is not needed. The same IR the old backend
wrote is still written; the only change is what lowers it from text to object. The
code generator does that, and `ld64.lld` links the result. Together they replace a
clang invocation plus a cc invocation. The full conformance suite passes through the
code generator the same way it does through Clang: 248 tests, 37 suites, 0 failures,
the leak checker on, and the same `hello` binary by size and exit code.

## The Darwin interface, and why the stubs used to fail

A managed installation on macOS links against the machine's own SDK: the `.tbd`
stubs in it describe libSystem exactly, and they are never redistributed. The
option of generating that interface instead was blocked for a while by
`ld64.lld` answering `could not load TAPI file … unsupported file type` for every
stub written by hand. The cause is in the pinned source, not in the YAML:

```cpp
// llvm/lib/TextAPI/TextStub.cpp, LLVM 21.1.0
Expected<FileType> TextAPIReader::canRead(MemoryBufferRef InputBuffer) {
  auto TAPIFile = InputBuffer.getBuffer().trim();
  …
  if (!TAPIFile.ends_with("..."))
    return createStringError(std::errc::not_supported, "unsupported file type");
```

The file has to end with a YAML document-end marker, `...`. Apple's stubs have
one; ours did not, so the reader rejected them before parsing a single field. The
second requirement is `dyld_stub_binder`: LLD wants it from libSystem for lazy
binding, and a stub without it fails with `undefined symbol: dyld_stub_binder`
even when every other symbol is present.

`tools/darwin/interface.sh` now writes a stub that satisfies both, and derives the
symbol set by fixpoint — link a probe, read every `undefined symbol: _x` LLD
reports, add it, repeat. Measured on macOS 27.2 arm64: 9 passes, 179 symbols, 1.5 KB
of stub, then `hello from kode-codegen` ran from a program linked against it with
no Apple SDK in the link at all. Strictness is preserved: importing `_strlen`,
which the stub does not list, fails the link with `undefined symbol: _strlen` and
writes no output. `-undefined dynamic_lookup` is used nowhere.

That path is not the default and the stub is not shipped. The default reads the
installed SDK, which is exact by construction; the generated interface describes
the symbols Kode's runtime imports from a library that is present at run time on
every macOS, and it is regenerated rather than trusted.

## Measured installed SDK (Phase 4, all-packs, 2026-11-28)

The four runtime packs were built, copied into the SDK, and packaged with
`tools/sdk/package.sh --llvm /tmp/llvm-build --kode target/release/kode --packs /tmp/k4-packs /tmp/packs_test_out`. The installed SDK at `/tmp/packs_test_out` is the verified end-to-end shape: its `VERSION` file records `llvm 21.1.0`, `lld 21.1.0`, and `llvm sha256 1672e3efb4c2affd62dbbe12ea898b28a451416c7d95c1bd0190c26cbe878825`, and its `SHA256SUMS` lists per-file checksums.

| Item | Bytes | MiB |
|---|---|---|
| `bin/kode` | 14,277,520 | 13.6 |
| `bin/kode-codegen` | 53,168 | 0.05 |
| `bin/ld64.lld` | 5,495,552 | 5.2 |
| `lib/libLLVM.dylib` (stripped) | 62,324,256 | 59.4 |
| Packs, all four targets (core + net each) | 45,255,054 | 43.2 |
| `VERSION`, `SHA256SUMS` | 1,198 | 0.001 |
| **Installed SDK, all packs** | **127,406,748** | **121.5** |
| **Compressed `tar.xz`, all packs** | **25,932,840** | **24.73** |

Every row is a sum of regular files in `/tmp/packs_test_out`, and the rows add up to the
total. The four packs are what make the all-packs install 121.5 MiB; without them the
same SDK is 82,151,694 B (78.3 MiB) installed and 19,815,016 B (18.9 MiB) as a `tar.xz`.
`libLLVM.dylib` is 72,707,136 B before the build strips it. A target pack is between
7.6 MiB (Windows) and 12.1 MiB (ARM64 Linux). The native install is under the 100 MB
target and both compressed archives are under 30 MB.

`kode doctor` on the installed SDK with `PATH=/tmp/packs_test_out/bin:/bin` (no env
vars) reports both the code generator and the linker as bundled at version 21.1.0:

   ok   backend  .../bin/kode-codegen (bundled): kode-codegen version 21.1.0 (LLVM 21.1.0, X86 AArch64)
   ok    linker  .../bin/ld64.lld (bundled): LLD 21.1.0

The code generator is the only LLVM-facing binary; the linker shares `libLLVM.dylib`
with it.

## The packaged SDK is relocatable

The tools find `libLLVM` through a path relative to themselves: the rpath is
`@loader_path/../lib`, not the build directory they were compiled in. Move the SDK,
or delete the LLVM build tree, and `bin/kode-codegen` and `bin/ld64.lld` still load
`lib/libLLVM.dylib` from the SDK. `tools/sdk/package.sh` sets that path and signs
the tool again. `tools/sdk/verify.sh` fails when a bundled macOS tool points
anywhere outside the SDK.

## Reproducing the toolchain

A clean checkout plus `tools/sdk/build.sh` builds the whole thing in one command.
It builds `kode-codegen` and the release compiler, then packages the SDK, running
`tools/llvm/build.sh` first when there is no complete LLVM build tree to reuse
(`$KODE_LLVM_BUILD`, then
`${KODE_LLVM_WORK:-$HOME/.cache/kode/llvm}/build`). A build tree that has
`libLLVM` and `lld` but no generated headers has only the headers rebuilt, so an
existing library is not thrown away.

```sh
tools/sdk/build.sh                 # ./kode-sdk
tools/sdk/build.sh /tmp/kode-sdk   # somewhere else
tools/sdk/build.sh --llvm /tmp/llvm-build --kode target/release/kode /tmp/kode-sdk
```

`--jobs N` limits both the LLVM build and cargo. `--jobs 1` keeps the machine
quiet, but a full LLVM build on one core takes hours; prefer an existing LLVM tree
for `--llvm` when only the code generator, compiler and packaging need to run. For
a direct `cargo build`, `-j 1` or `CARGO_BUILD_JOBS=1` does the same.

The same work happens step by step, when a piece needs to be built or inspected on
its own. Nothing is installed system-wide and nothing touches a global Rust, Clang,
Zig, LLVM or package installation. The LLVM source archive is verified against the
SHA-256 pinned in `tools/llvm/pins.env` before it is extracted.

```sh
tools/llvm/build.sh
tools/kode-codegen/build.sh "$(pwd)/__llvm"
cargo build --release -p kode-cli
tools/sdk/package.sh --llvm "$(pwd)/__llvm" --kode target/release/kode
```

Packs (cross-compiled with Zig, isolated to `~/.cache` and `/tmp/k4-*`) come from
`tools/packs/build-packs.sh`. Zig is **release engineering only**: a user installing
Kode gets the pack, never Zig.

## macOS linking (the one real blocker, solved)

LLD links a Mach-O executable against `libSystem` the same way `cc` does, by reading
the SDK's text stub libraries (`.tbd`). The SDK on macOS 26 lists
`arm64e.x1-macos` among every stub's architectures, and LLVM 21's TAPI parser
rejects the whole file as malformed because it has never heard of that spelling. The
fix is not to drop link-time checking (`-undefined dynamic_lookup`): it is to leave
that one architecture out of a private copy, derived from the user's own SDK on their
machine, never shipped.

`crates/kode-toolchain/src/sysroot.rs` implements this: it finds the SDK (or
`KODE_SDKROOT`), fingerprints it, writes a filtered copy of every `.tbd` inside a
managed cache, and passes that copy to `-syslibroot`. This SDK links with it, and
`otool -L` shows a real `/usr/lib/libSystem.B.dylib` dependency, not a dynamic
lookup. If no SDK is found, the error says so explicitly: "linking a macOS program
needs the system library interfaces from an SDK, and none was found".

What is not resolved is redistribution. Apple's `.tbd` files are part of the Xcode
SDK; shipping them in a Kode package is a licensing question this toolchain does not
answer. The short- and medium-term shapes are: (1) users install the command line
tools and this toolchain links against them (one extra step, no download from us),
or (2) Kode generates a stub library from the symbols it actually uses (a separate
engineering step, with a licensing review), which would make a truly stand-alone
macOS install possible. Until (2) is built, macOS needs either the user's SDK or the
user's CLT.

`-undefined dynamic_lookup` is gone from the Mach-O linker path (the installed SDK
links strictly against the filtered sysroot). It was the prototype's escape hatch while
the SDK issue was being solved; the installed SDK no longer uses it, and the bundle
path never will.

## Linux and Windows (linked only)

There is no Docker, QEMU or Wine on this machine, so no non-macOS binary is
executed in this phase. Those packs are built, their archives are correct, and
linking was exercised on Linux via Zig's sysroot (the musl binary is 4.36 MB,
statically linked, and `PT_GNU_STACK` is non-executable — the one flag Zig drops
that matters for security). They are marked `linked only` on any execution claim.

Windows is a blocker: the `x86_64-pc-windows-gnu` pack builds, but `lld-link`
reports `undefined symbol: WakeByAddressSingle` (Zig's MinGW has no
`libsynchronization`, worked around with `-lapi-ms-win-core-synch-l1-2-0`) and then
`undefined symbol: aws_lc_0_47_0_CRYPTO_library_init` — `aws-lc-rs`'s C backend was
not produced for `x86_64-w64-windows-gnu` in this build, so the networking archive
cannot be linked. A pack that can only cover non-network programs is a partial pack;
label it explicitly and do not gate the whole release on it.

## Debug builds and backtraces

Default builds carry no debug information. Pass `-g` or `--debug-info` (or
`--debug`, which also skips the MIR optimizer) to emit DWARF line tables:

```
kode build --debug app.kode -o app
./app
```

A runtime error in a debug build prints a `backtrace:` with source file and
line frames. Line tables embed source paths, so treat debug binaries as
debug artifacts. `-g` keeps the normal optimisation level; `--debug` matches
the old flag and skips MIR optimisation while clang still runs at `-O2`.

Platform notes (ADR 0063):

- **macOS:** the linker keeps DWARF in `<output>.dSYM`; the debug link runs
  `dsymutil` and the runtime resolves frames with `atos -i`. Keep the `.dSYM`
  next to the executable when you move it.
- **Linux:** `addr2line` resolves frames from the executable. If it is not
  installed, the trace prints raw addresses.
- **Windows:** line metadata is emitted, but the runtime has no PDB reader
  and prints raw return addresses. File:line backtraces are supported on
  macOS and Linux only in this slice.

Imported files currently share the main file's debug file entry; line
numbers are still recorded. Coverage and per-file debug locations are not
part of this feature.

## Linking C libraries (`extern fn`)

`extern fn` declarations call C symbols (ADR 0062, ADR 0076). Parameters can
be `int`, `float`, `bool`, `ptr`, `string` or a named-function callback
`fn(...) -> ...` with scalar or `ptr` parameters; results can be `int`,
`float`, `bool`, `ptr` or nothing. String arguments are copied to a temporary
NUL-terminated C buffer around the call. Capturing closures cannot be
callbacks, and string returns and ownership transfer are rejected with E0427.
C structs can be passed and returned by value after they are declared with
`extern struct` (ADR 0077). Link a named library and give its folder when it is not
on the system search path:

```
kode build app.kode --link-search ./libs --link-lib fixture
kode run app.kode --link-lib m
```

Both flags are repeatable and passed to the linker as `-L<dir>` and `-l<name>`.
The target's own system libraries are still linked, so libc symbols such as
`llabs` need no flag. A wrong C signature is an unsafe boundary: Kode checks
only the declared scalar types.

## Packs and target management

```sh
kode target list          # every target the compiler knows, and what is installed
kode target add <dir>     # install a pack after verifying its manifest (atomic)
kode target remove <name> # remove an installed pack
kode build --target <name> # compile for a target (refused if no pack is installed)
```

`wasm32-wasi` is the exception to the pack rule: it uses the embedded C shim in
`tools/wasm/runtime.c`, compiled with `clang --target=wasm32-unknown-wasi` and
linked with `wasm-ld` or `rust-lld -flavor wasm`. Set `KODE_WASM_CC` and
`KODE_WASM_LD` to override those tools. Build a module with
`kode build --target wasm32-wasi prog.kode -o prog.wasm` and run it with a WASI
preview 1 runtime; `kode run` does not execute wasm. Only scalar printing and
checked `int` arithmetic are supported in this preview (ADR 0064).

A pack is verified three times: on install (digest matches), before code generation
(ABI and layout match the compiler's, `kode_min` ≤ the running version), and at
link time (the archive it names is present). A pack edited by hand, or fetched from
the wrong place, fails one of these and is refused. The install is atomic: it is
copied to a dot-prefixed sibling and renamed, so a crashed or concurrent build never
leaves a half-installed pack.

Signatures and digests live in `SHA256SUMS` and in each pack's `pack.toml`. No
signature scheme is shipped yet — that is validation, not shipping.

## Design notes

- The toolchain is resolved at run time by `crates/kode-toolchain`: the same `kode`
  binary works in a managed installation (bundled tools) and in a source checkout
  (system `clang`/`cc`). A bundle that is present but broken is an error naming the
  file, not a silent step sideways to `clang`, because a build that works on the
  developer's machine and not on a user's is worse than one that fails in both.
- `KODE_CLANG` and `KODE_CC` are preserved as explicit overrides, for exactly the
  cases the old code covered. `KODE_CODEGEN` names the code generator explicitly.
- `KODE_HOME` overrides the installation root the binary discovers from its own
  location.
- `KODE_SDKROOT` overrides the SDK the macOS linker reads.
- `KODE_CACHE_DIR` overrides where the managed macOS stub cache is written.
- `KODE_NO_STRIP=1` opts out of `--release` stripping (it is best-effort, not a
  dependency); `KODE_STRIP=<tool>` names another one.
- `KODE_INCREMENTAL_CACHE=<dir>` sets the incremental cache folder;
  `KODE_INCREMENTAL_CACHE=off` (or `0`) disables it for every command, as does
  `--no-cache` for one run. `kode check` replays or selectively rechecks, and
  `kode build`/`run`/`test` reuse per-function objects, executables and passing
  test output when source, manifest, import-watch and option hashes still match
  (ADR 0073).

## Incremental caches

`kode check`, `build`, `run` and `test` keep content-addressed state under the
user cache folder (macOS `~/Library/Caches/kode/incremental`, Windows
`%LOCALAPPDATA%\kode\incremental`, Linux `$XDG_CACHE_HOME/kode/incremental` or
`~/.cache/kode/incremental`). Set `KODE_INCREMENTAL_CACHE=<dir>` to move it, or
`KODE_INCREMENTAL_CACHE=off` / `--no-cache` to disable it. Deleting the folder is
always safe: the next run is a clean build. Debug info, wasm, non-clang codegen,
changed generic-using files and interface changes fall back to whole-program
checking or whole-module compilation; cache errors never fail a build. Measured
cold/warm one-line-edit numbers are in `benchmarks/report.md`.

## What remains for release quality

1. Fold `kode-codegen` and `ld64.lld` into `kode` so the two shell tools and
   `KODE_CLANG`/`KODE_CC` disappear and installation is really one untar plus one
   `PATH` entry. The seams exist; a C tool in a Rust workspace is a design decision,
   not a technical unknown.
2. Either pin LLVM to the SDK generation it must link against (so `-syslibroot`
   always works) or build a stub library from the symbols Kode uses (licensing
   review), so macOS can ship without the user's SDK.
3. Teach the archive splitter to run on a cross pack, and rebuild Windows with
   `aws-lc-rs`'s C backend, so the pack can carry TLS.
4. Run the full suite for every supported optimisation profile through the bundled
   path, on a clean machine, and report the perf numbers.
5. Ship `SHA256SUMS` signing and an uninstall path.

## Size budgets

The compiler embeds the runtime, so a release has to watch four numbers, and
`tools/size-gate.sh` prints all of them against their budgets:

```
tools/size-gate.sh --compiler target/release/kode \
  --native-sdk kode-sdk --all-packs-sdk kode-sdk-all --packs packs-dir
```

| artifact | budget | variable |
|---|---:|---|
| `kode` | 15 MB | `KODE_MAX_COMPILER_BYTES` |
| native SDK | 100 MiB | `KODE_MAX_NATIVE_SDK_BYTES` |
| native SDK, gzip -9 | 30 MiB | `KODE_MAX_SDK_COMPRESSED` |
| each installed pack | none by default | `KODE_MAX_PACK_BYTES` |

The native install and the all-packs install are measured apart on purpose: a
pack is an optional download and must not hide behind a small compiler. The gate
exits non-zero on a breach, and `crates/kode-cli/tests/embed.rs` fails the test
suite if the two embedded halves are identical or if `kode doctor` disagrees with
what `build.rs` wrote. Raise a budget deliberately, in the same commit that
explains what grew, rather than by editing the number the report printed.
