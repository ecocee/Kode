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
# The runtime record this SDK's compiler emits. Every pack is checked against
# these two values before it is installed, so an SDK can never ship a pack whose
# lists are indexed with different offsets than the compiler writes.
abi=0006
layout="kode-layout/abi=0006/layout=3/hdr=16/rc=0/kind=8/refmask=16/weakmask=24/weakrc=32/field=40/mask=bitset64/ext=16/list=list-v1/len=16/cap=24/data=32/map=map-v1/mapptr=16"

mkdir -p "$output/bin" "$output/lib" "$output/share"

# Binaries: the compiler, the LLVM C-API code generator and LLD. The code
# generator is built against the LLVM tree rather than committed, so a checkout
# that has not run its build script fails here with the command to run.
codegen="$repo_root/tools/kode-codegen/kode-codegen"
if [ ! -x "$codegen" ]; then
  echo "package.sh: $codegen is missing; build it with tools/kode-codegen/build.sh <llvm-build-dir>" >&2
  exit 1
fi
cp "$kode" "$output/bin/kode"
cp "$codegen" "$output/bin/kode-codegen"
if [ -f "$llvm/bin/lld" ]; then
  cp "$llvm/bin/lld" "$output/bin/ld64.lld"
else
  echo "package.sh: $llvm/bin/lld not found; macOS linking needs a built lld" >&2
  exit 1
fi
chmod +x "$output/bin/kode" "$output/bin/kode-codegen" "$output/bin/ld64.lld"

# A macOS binary records the library search path it was linked with about. For a
# tool built from a scratch build tree that path is an absolute directory (for
# example /private/tmp/llvm-hdr-build/lib), so the packaged copy would stop
# loading libLLVM as soon as the build tree is deleted. Replace every absolute
# rpath with one that is relative to the binary, so the SDK works wherever it is
# unpacked.
relocatable() {
  tool=$1
  [ "$(uname -s)" = Darwin ] || return 0
  command -v install_name_tool >/dev/null 2>&1 || return 0
  otool -l "$tool" | grep -q LC_RPATH || return 0
  otool -l "$tool" | awk '/LC_RPATH/{f=1} f&&/path /{print $2; f=0}' |
  while read -r rpath; do
    case "$rpath" in
      '@loader_path/'*|'@executable_path/'*) continue ;;
    esac
    install_name_tool -delete_rpath "$rpath" "$tool" 2>/dev/null || true
  done
  otool -l "$tool" | grep -q '@loader_path/../lib' ||
    install_name_tool -add_rpath '@loader_path/../lib' "$tool"
  # Editing a Mach-O file voids its code signature; an ad-hoc signature keeps
  # macOS from killing the tool on a machine with a strict policy.
  codesign --force --sign - "$tool" >/dev/null 2>&1 || true
}
relocatable "$output/bin/kode"
relocatable "$output/bin/kode-codegen"
relocatable "$output/bin/ld64.lld"

# One LLD binary serves three flavours, chosen by the name it is invoked under.
# Mach-O needs `ld64.lld`; ELF and PE packs link with `ld.lld` and `lld-link`.
# They are hard links to the same bytes, so the SDK carries one copy of LLD.
for alias in ld.lld lld-link; do
  if [ ! -e "$output/bin/$alias" ]; then
    ln "$output/bin/ld64.lld" "$output/bin/$alias" 2>/dev/null || \
      cp "$output/bin/ld64.lld" "$output/bin/$alias"
  fi
done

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

# Install the bundled runtime packs (foreign targets) under
# lib/kode/runtimes/<name>. A pack is shipped whole or not at all: a directory
# with an archive but no manifest is exactly what made the last SDK advertise
# four targets that `kode target add` refused.
if [ -n "${packs:-}" ]; then
  [ -d "$packs" ] || { echo "package.sh: --packs $packs is not a directory" >&2; exit 1; }
  shipped=0
  for packdir in "$packs"/*/; do
    [ -d "$packdir" ] || continue
    name=$(basename "$packdir")
    for required in libkode_rt.a pack.toml sha256.archives; do
      if [ ! -f "$packdir/$required" ]; then
        echo "package.sh: pack $name has no $required; refusing to ship an unusable target" >&2
        exit 1
      fi
    done
    grep -qx "abi = $abi" "$packdir/pack.toml" || {
      echo "package.sh: pack $name is not runtime ABI $abi; this SDK would mis-index its lists" >&2
      exit 1
    }
    if ! grep -qx "layout = $layout" "$packdir/pack.toml"; then
      echo "package.sh: pack $name was built with another list layout than this SDK emits" >&2
      exit 1
    fi
    grep -qx "status = verified" "$packdir/pack.toml" || {
      echo "package.sh: pack $name is not marked verified; it is not shipped" >&2
      exit 1
    }
    if ! ( cd "$packdir" && shasum -a 256 -c sha256.archives >/dev/null 2>&1 ); then
      echo "package.sh: pack $name does not match its own checksums" >&2
      exit 1
    fi
    dest="$output/lib/kode/runtimes/$name"
    mkdir -p "$dest"
    cp "$packdir/libkode_rt.a" "$packdir/pack.toml" "$packdir/sha256.archives" "$dest/"
    if [ -d "$packdir/sysroot" ]; then
      cp -R "$packdir/sysroot" "$dest/sysroot"
    fi
    shipped=$((shipped + 1))
  done
  echo "package.sh: $shipped pack(s) installed"
fi

# Version and integrity metadata: a one-liner of the version and the checksums of
# every shipped binary, so an installer or an installer script can verify the
# download before it is used.
cat > "$output/VERSION" <<.VERSION
kode $(cat "$kode/../../crates/kode-cli/Cargo.toml" 2>/dev/null | grep '^version ' | head -1 | cut -d= -f2 | tr -d ' ' || cargo --version 2>/dev/null || echo "0.0.0+")
llvm $LLVM_VERSION (X86, AArch64; no clang)
lld $LLVM_VERSION
runtime abi $abi
layout $layout
llvm sha256 $LLVM_SHA256
.VERSION

# SHA256SUMS: sha256 of every file in the SDK, one per line, in the shape
# `shasum -c` reads. `sha256sum` is GNU-only, so the empty file it left on macOS
# is what this replaces.
( cd "$output"
  find . -type f ! -name SHA256SUMS | sort | while read -r f; do
    shasum -a 256 "$f"
  done
) > "$output/SHA256SUMS"
[ -s "$output/SHA256SUMS" ] || { echo "package.sh: wrote no checksums" >&2; exit 1; }

# The release gate: an SDK that would install a broken pack is not finished.
sh "$repo_root/tools/sdk/verify.sh" "$output"

echo "installed: $(du -sk "$output" | cut -f1) KB"
echo "  compiler:         $(du -k "$output/bin/kode" | cut -f1) KB"
echo "  codegen:         $(du -k "$output/bin/kode-codegen" | cut -f1) KB"
echo "  lld:             $(du -k "$output/bin/ld64.lld" | cut -f1) KB"
echo "  LLVM library:    $(du -k "$output/lib/$cplib" | cut -f1) KB"
echo "  host runtime:    embedded in the compiler (not shipped)"
total_packs=$(du -sk "$output/lib/kode/runtimes" 2>/dev/null | cut -f1)
echo "  packs:           ${total_packs:-0} KB"
