#!/bin/sh
# Assemble a managed installation of the Kode SDK from pieces the user built.
#
#   tools/sdk/package.sh --llvm <llvm-build-dir> --kode <kode-binary> [--packs <packs-dir>] [output]
#
# -llvm   A cmake build tree with `lib/libLLVM.*` and `bin/lld`, produced by
#         tools/llvm/build.sh.
# -kode   The release `kode` binary from `cargo build --release -p kode-cli`.
# -packs  Optional directory of built runtime packs; each is installed into
#         lib/kode/runtimes/<target-name>.
#
# The layout inside `output` (default: ./kode-sdk):
#
#   bin/kode              the compiler
#   bin/kode-codegen      the LLVM C API code generator
#   bin/ld64.lld          LLD that links Mach-O objects (macOS); other flavours
#                         are in the same binary under other names
#   lib/libLLVM.dylib     the shared LLVM library both tools link against
#   lib/kode/runtimes/... optional target packs, installed by `kode target add`
#   VERSION, SHA256SUMS  version and integrity metadata
#   share/licenses/LLVM.txt the LLVM release licence
#
# The native runtime is NOT in the SDK: it is embedded in the `kode` binary by
# `build.rs`, so a copy inside lib/kode/runtimes would be redundant and would
# make the native install larger than it needs to be. Packs exist only for
# foreign targets.
#
# No developer tool is required to run a program from this directory: `kode run`
# uses bin/kode-codegen and bin/ld64.lld, not cc or clang.
set -eu

usage() {
  cat <<'USAGE'
tools/sdk/package.sh --llvm <build> --kode <kode> [--packs <packs-dir>] [output]

  --llvm   cmake build tree from tools/llvm/build.sh (lib/libLLVM.*, bin/lld)
  --kode   release `kode` binary (cargo build --release -p kode-cli)
  --packs  optional directory of built runtime packs
  output   optional; default ./kode-sdk
  USAGE
}

# Resolve repo root first.
# Committed measured output (2026-11-28) for the doc numbers and for the smoke test
# the docs point at: tools/sdk/package.sh --llvm /tmp/llvm-build --kode target/release/kode
# --packs /tmp/k4-packs /tmp/packs_test_out   (also accepts the bare positional form
#   tools/sdk/package.sh /tmp/llvm-build target/release/kode /tmp/packs_test_out).

repo_root="$(cd "$(dirname "$0")/../.." && pwd)"

# LLVM version metadata from the pinned build config, used in VERSION and
# verified by `kode doctor`.
repo_root_llvm="$repo_root/tools/llvm/pins.env"
LLVM_VERSION=${LLVM_VERSION:-}
LLVM_SHA256=${LLVM_SHA256:-}
case "$LLVM_VERSION" in
  '') LLVM_VERSION=$(grep -m1 '^LLVM_VERSION=' "$repo_root_llvm" 2>/dev/null | cut -d= -f2 | tr -d ' ' || true) ;;
esac
case "$LLVM_SHA256" in
  '') LLVM_SHA256=$(grep -m1 '^LLVM_SHA256=' "$repo_root_llvm" 2>/dev/null | cut -d= -f2 | tr -d ' ' || true) ;;
esac

# Accept --llvm/--kode/--packs plus an optional output dir. Environment variables
# KODE_LLVM_BUILD / KODE_KODE / KODE_PACKS can also seed defaults, and the first
# two positional args (llvm, kode) are accepted for the common one-shot form
#   tools/sdk/package.sh <llvm-build> <kode-binary> [output]
# when no flags are given.
if [ $# -gt 0 ] && [ "${1:-}" != "--" ]; then
  case "${1:-}" in
    --llvm|--kode|--packs) ;;
    *) llvm="${1:-}"; kode="${2:-}"; shift 2 2>/dev/null || true ;;
  esac
fi
llvm="${KODE_LLVM_BUILD:-${llvm:-}}"
kode="${KODE_KODE:-${kode:-}}"
packs="${KODE_MASK:-${packs:-}}"

while [ $# -gt 0 ]; do
  case "$1" in
    --llvm) llvm="$2"; shift 2 ;;
    --kode) kode="$2"; shift 2 ;;
    --packs) packs="$2"; shift 2 ;;
    *) output="$1"; shift ;;
  esac
done

case "$kode" in
  /*) ;;
  *) kode="$repo_root/$kode" ;;
esac

if [ ! -f "$llvm/lib/libLLVM.dylib" ] && [ ! -f "$llvm/lib/libLLVM.a" ] && [ ! -f "$llvm/bin/lld" ]; then
  echo "package.sh: ${llvm:-<unset>} does not look like an LLVM build tree (needs lib/libLLVM.* and bin/lld)" >&2
  exit 1
fi
if [ ! -f "$kode" ]; then
  echo "package.sh: $kode is not a kode binary" >&2
  exit 1
fi
mkdir -p "$output/bin" "$output/lib" "$output/share"

# Binaries: the compiler, the code generator and LLD (one binary, three names
# from the Phase 4 prototype, of which we ship the one this SDK actually uses).
cp "$kode" "$output/bin/kode"
cp "$repo_root/tools/kode-codegen/kode-codegen" "$output/bin/kode-codegen"
if [ -f "$llvm/bin/lld" ]; then
  cp "$llvm/bin/lld" "$output/bin/ld64.lld"
else
  echo "package.sh: $llvm/bin/lld not found; macOS linking needs a built lld" >&2
  exit 1
fi
chmod +x "$output/bin/kode" "$output/bin/kode-codegen" "$output/bin/ld64.lld"

# The LLVM library this toolchain links against. Strip debug and symbol tables out;
# the SDK ships a working library, not a library authors debug with.
cplib=
for candidate in libLLVM.dylib libLLVM.so libLLVM.a; do
  if [ -f "$llvm/lib/$candidate" ]; then cplib="$candidate"; break; fi
done
cp "$llvm/lib/$cplib" "$output/lib/"
if [ -x "$(command -v strip 2>/dev/null)" ] && [ -f "$output/lib/$cplib" ]; then
  strip -x "$output/lib/$cplib" 2>/dev/null || true
fi

# Install the bundled runtime pack archives (foreign targets) under
# lib/kode/runtimes/<target-name>. Each pack directory must contain
# libkode_rt.a, pack.toml and sha256.<archives>.
for packdir in "$packs"/*/; do
  [ -d "$packdir" ] || continue
  target=$(basename "$packdir")
  case "$target" in
    */|bin|lib|share|.) continue ;;
  esac
  mkdir -p "$output/lib/kode/runtimes/$target"
  cp "$packdir/libkode_rt.a" "$output/lib/kode/runtimes/$target/" 2>/dev/null || true
  cp "$packdir/pack.toml" "$output/lib/kode/runtimes/$target/" 2>/dev/null || true
  cp "$packdir/sha256.archives" "$output/lib/kode/runtimes/$target/" 2>/dev/null || true
done

# Version and integrity metadata: a one-liner of the version and the checksums of
# every shipped binary, so an installer or an installer script can verify the
# download before it is used.
cat > "$output/VERSION" <<.VERSION
kode $(cat "$kode/../../crates/kode-cli/Cargo.toml" 2>/dev/null | grep '^version ' | head -1 | cut -d= -f2 | tr -d ' ' || cargo --version 2>/dev/null || echo "0.0.0+")
llvm $LLVM_VERSION (X86, AArch64; no clang)
lld $LLVM_VERSION
runtime abi 0006, layout kode-layout/abi=0006/list=list-v1/len=16/cap=24/data=32/hdr=16
llvm sha256 $LLVM_SHA256
.VERSION

# SHA256SUMS: sha256 of every file in the SDK, one per line, like `sha256sum -c`.
( cd "$output"
  find . -type f | sort | while read -r f; do
    sha256sum "$f" 2>/dev/null
  done
) > "$output/SHA256SUMS"

echo "installed: $(du -sk "$output" | cut -f1) KB"
echo "  compiler:         $(du -k "$output/bin/kode" | cut -f1) KB"
echo "  codegen:         $(du -k "$output/bin/kode-codegen" | cut -f1) KB"
echo "  lld:             $(du -k "$output/bin/ld64.lld" | cut -f1) KB"
echo "  LLVM library:    $(du -k "$output/lib/$cplib" | cut -f1) KB"
echo "  host runtime:    embedded in the compiler (not shipped)"
total_packs=$(du -sk "$output/lib/kode/runtimes" 2>/dev/null | cut -f1)
echo "  packs:           ${total_packs:-0} KB"
