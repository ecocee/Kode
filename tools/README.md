# Toolchain tooling

The scripts here turn a clean checkout plus a network connection into a
reproducible, offline-able Kode toolchain and its runtime packs. Nothing here
modifies a global Rust, Clang, Zig, LLVM or package installation.

## What is where

| Path | What it does |
|---|---|
| `tools/llvm/build.sh` | downloads (once), verifies (once) and builds a pinned LLVM 21.1.0 + LLD, sharing one library |
| `tools/llvm/pins.env` | the pinned LLVM version and the SHA-256 of its source archive, verified on every build |
| `tools/kode-codegen/kode-codegen.c` | the linker's object generator, written in C against the LLVM C API (no clang, no C frontend) |
| `tools/kode-codegen/build.sh` | builds `kode-codegen` against a built LLVM |
| `tools/sdk/build.sh` | one command: builds `kode-codegen` and the release compiler, then packages the managed SDK (building LLVM first when it is missing) |
| `tools/sdk/package.sh` | assembles a managed installation from a built LLVM, the built `kode` and optional packs |
| `tools/packs/build-packs.sh` | cross-builds `kode-rt` into a pack directory for each target, with a `pack.toml` and a SHA-256 digest |
| `crates/kode-toolchain/` | resolves bundles vs system tools at run time, so the same `kode` binary works in either mode (see `crates/kode-toolchain/src/lib.rs`) |

## How a checkout reproduces the toolchain

One command builds the code generator, the release compiler and the SDK:

```sh
tools/sdk/build.sh
```

It reuses a complete LLVM tree from `$KODE_LLVM_BUILD` or
`${KODE_LLVM_WORK:-$HOME/.cache/kode/llvm}/build`; when neither exists it runs
`tools/llvm/build.sh` first (about 35 minutes). A copied build tree that has
`libLLVM` and `lld` but no generated headers has just the headers rebuilt, so an
existing library is not thrown away. The output defaults to `./kode-sdk`; pass a
path as the last argument to put it elsewhere.

```sh
tools/sdk/build.sh --packs /tmp/k4-packs /tmp/kode-sdk
```

`--jobs` limits both the LLVM build and cargo; without it they use every core.
`tools/sdk/build.sh --jobs 1` keeps a laptop quiet, at the cost of a much slower
LLVM build (a full build on one core takes hours, so point `--llvm` at an existing
tree when you only need the code generator, compiler and packaging).

The same work, step by step, when a piece needs to be built or inspected on its
own:

```sh
# 1. Pinned LLVM + LLD, verified against the digest in pins.env.
tools/llvm/build.sh

# 2. The code generator against that LLVM.
tools/kode-codegen/build.sh "$(pwd)/__llvm"

# 3. Release compiler.
cargo build --release -p kode-cli

# 4. SDK installation: compiler + codegen + LLD + LLVM + (optional) packs.
tools/sdk/package.sh \
  --llvm "$(pwd)/__llvm" \
  --kode target/release/kode
```

After that, a program built from that installation uses **no** `cc`, `clang`,
LLVM-tool binaries, Zig, Rust or system SDK on PATH. The proof is the smoke test
that runs with `PATH` set to the installation plus `/bin` and nothing else.

```sh
env -i HOME=/tmp/h PATH=/tmp/packs_test_out/bin:/bin \
  /tmp/packs_test_out/bin/kode doctor
```

## Runtime packs

Packs are built across-host with Zig (it acts as the cross-compiler, nothing is
installed: the toolchain is `CC_x86_64_unknown_linux_gnu=/tmp/k4-zig/zig cc
-target x86_64-linux-gnu` etc.). Zig is *release engineering only*; a user
installing Kode gets the archive, not Zig.

```sh
tools/packs/build-packs.sh --targets linux-x64,linux-aarch64,linux-x64-msl,linux-arm64-msl,windows-x64
```

A pack is a directory with a `pack.toml` (see `crates/kode-toolchain/src/pack.rs`)
that names the target, the ABI and layout this compiler emits, the archives, any
sysroot, and a `sha256.*` line per file. Installing one is `kode target add
<dir>`, which validates the manifest and copies it atomically.

Packs are **not** committed. Neither the LLVM source archive nor the LLVM build
tree is. They are cached under `~/.cache/kode/llvm` (or `KODE_LLVM_WORK`).

## What is not built here, and is not (yet) supported

- Windows and Linux binaries are **linked only**. There is no container, VM or Wine
  on this machine, so nothing non-macOS is executed. Mark `linked only` on any
  claim about execution on those platforms.
- macOS strict linking needs the user's own SDK's `.tbd` files, filtered so that
  LLVM 21's TAPI reader can parse them; see `crates/kode-toolchain/src/sysroot.rs`.
  That is what `kode build --target macos-aarch64` does when a SDK is present, and
  it is what this SDK links with. No `.tbd` is redistributed. The installed SDK links
  strictly (no `-undefined dynamic_lookup`); the prototype `/tmp/kode-sdk` used the
  shimmed path with that escape hatch, which is now gone from the verified shape.
- A pack for `windows-x64` builds but does not link here: `aws-lc-rs`'s C backend
  is not produced for `x86_64-w64-windows-gnu` in this build, so the networking
  archive cannot be linked. That is a remaining blocker, not a suspended one.

## Versioning

The toolchain is LLVM 21.1.0 throughout: `tools/llvm/pins.env` pins the version and
SHA-256, `tools/llvm/build.sh` builds `libLLVM.dylib` (stripped 62,324,256 B) and
`lld` (5,495,552 B) from source with no Clang/LLDB/MLIR/tools and two backends
(X86, AArch64), `tools/kode-codegen/build.sh` builds the 52 KB C code generator
against that library, and `kode doctor` compares a bundled tool's reported version
against the `LLVM_BACKEND_MAJOR` the compiler was built against (== 21), refusing a
bundled backend older than that. The macOS SDK on this machine is newer than LLVM 21
(its stubs list `arm64e.x1-macos`), so the linker reads a filtered copy of the SDK's
`.tbd` stubs through `-syslibroot` and passes no `-undefined dynamic_lookup`; the
machine still needs its own SDK or CLT at build time.

`tools/llvm/pins.env` pins the LLVM release. `kode-toolchain` resolves the
code generator at run time, so the same `kode` binary does not pin it at compile
time; the version seen by `kode doctor` is the one the installed code generator
reports. A pack records `kode_min` so a pack built for an older compiler is
refused before any IR is generated.
