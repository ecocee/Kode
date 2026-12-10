#!/bin/sh
# Assemble the Windows x86_64 managed SDK from pieces built on a Windows host.
#
#   tools/sdk/package-windows.sh \
#     --kode <kode.exe> --codegen <kode-codegen.exe> \
#     --llvm <llvm-build-dir> --lld <lld-build-dir> \
#     --packs <packs-dir> --version <version> [output.zip]
#
# The layout matches tools/sdk/package.sh, adjusted for PE/COFF:
#
#   bin/kode.exe              the compiler
#   bin/kode-codegen.exe      the LLVM C API code generator
#   bin/lld-link.exe          LLD (PE flavour); ld.lld.exe and ld64.lld.exe are
#                             copies of the same bytes
#   bin/*.dll                 the LLVM shared library the tools load
#   lib/kode/runtimes/...     runtime packs (windows-x86_64 includes its sysroot)
#   VERSION, SHA256SUMS       version and integrity metadata
#
# This script only assembles and zips; it does not build LLVM. Produce the
# pieces from a Windows LLVM/LLD build (not scripted here yet),
# tools/kode-codegen/build.sh and tools/packs/build-packs.sh first.
set -eu

usage() {
  cat <<'USAGE'
tools/sdk/package-windows.sh --kode <kode.exe> --codegen <kode-codegen.exe>
  --llvm <llvm-build-dir> --lld <lld-build-dir> --packs <packs-dir>
  --version <version> [output.zip]
USAGE
}

kode=
codegen=
llvm=
lld=
packs=
version=
output=

while [ $# -gt 0 ]; do
  case "$1" in
    --kode) kode=$2; shift 2 ;;
    --codegen) codegen=$2; shift 2 ;;
    --llvm) llvm=$2; shift 2 ;;
    --lld) lld=$2; shift 2 ;;
    --packs) packs=$2; shift 2 ;;
    --version) version=$2; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) output=$1; shift ;;
  esac
done

[ -n "$kode" ] && [ -f "$kode" ] || { echo "package-windows: --kode is not a file" >&2; exit 1; }
[ -n "$codegen" ] && [ -f "$codegen" ] || { echo "package-windows: --codegen is not a file" >&2; exit 1; }
[ -n "$llvm" ] && [ -d "$llvm" ] || { echo "package-windows: --llvm is not a directory" >&2; exit 1; }
[ -n "$lld" ] && [ -d "$lld" ] || { echo "package-windows: --lld is not a directory" >&2; exit 1; }
[ -n "$version" ] || { echo "package-windows: --version is required" >&2; exit 1; }
[ -n "$output" ] || output="kode-${version}-windows-x86_64-sdk.zip"

# A staging directory so the zip never contains a stray build path.
stage=$(mktemp -d 2>/dev/null || echo "kode-sdk-stage.$$")
trap 'rm -rf "$stage"' EXIT INT TERM
mkdir -p "$stage/bin" "$stage/lib" "$stage/share/licenses" "$stage/lib/kode/runtimes"

cp "$kode" "$stage/bin/kode.exe"
cp "$codegen" "$stage/bin/kode-codegen.exe"

lld_exe=
for candidate in "$lld/lld-link.exe" "$lld/bin/lld-link.exe" "$lld/lld.exe" "$lld/bin/lld.exe"; do
  if [ -f "$candidate" ]; then lld_exe=$candidate; break; fi
done
[ -n "$lld_exe" ] || { echo "package-windows: no lld-link.exe under $lld" >&2; exit 1; }
cp "$lld_exe" "$stage/bin/lld-link.exe"
# One LLD serves three flavours by argv[0]; ship copies, not symlinks, because
# Windows tools and zip readers handle symlinks poorly.
cp "$lld_exe" "$stage/bin/ld.lld.exe"
cp "$lld_exe" "$stage/bin/ld64.lld.exe"

# The LLVM shared library (LLVM-C.dll / LLVM.dll / libLLVM.dll) and any sibling
# DLLs it needs. On Windows a DLL is found beside the executable, so they live
# in bin/ next to kode-codegen.exe and lld-link.exe.
found_dll=0
for dir in "$llvm/bin" "$llvm/lib" "$llvm"; do
  [ -d "$dir" ] || continue
  for dll in "$dir"/*.dll; do
    [ -f "$dll" ] || continue
    cp "$dll" "$stage/bin/"
    found_dll=$((found_dll + 1))
  done
done
[ "$found_dll" -gt 0 ] || { echo "package-windows: no *.dll found under $llvm" >&2; exit 1; }

# LLVM licence (the pinned version's text ships with the source archive).
for candidate in "$llvm/LICENSE.TXT" "$llvm/../llvm-project-21.1.0.src/llvm/LICENSE.TXT" "$(dirname "$llvm")/LICENSE.TXT"; do
  if [ -f "$candidate" ]; then cp "$candidate" "$stage/share/licenses/LLVM.txt"; break; fi
done

# Runtime packs. A pack is shipped whole or not at all, and it must be verified
# and match the compiler's list layout.
abi=0006
layout="kode-layout/abi=0006/layout=3/hdr=16/rc=0/kind=8/refmask=16/weakmask=24/weakrc=32/field=40/mask=bitset64/ext=16/list=list-v1/len=16/cap=24/data=32/map=map-v1/mapptr=16"
if [ -n "$packs" ]; then
  [ -d "$packs" ] || { echo "package-windows: --packs is not a directory" >&2; exit 1; }
  shipped=0
  for packdir in "$packs"/*/; do
    [ -d "$packdir" ] || continue
    name=$(basename "$packdir")
    for required in libkode_rt.a pack.toml sha256.archives; do
      [ -f "$packdir/$required" ] || { echo "package-windows: pack $name has no $required" >&2; exit 1; }
    done
    grep -qx "abi = $abi" "$packdir/pack.toml" || { echo "package-windows: pack $name is ABI-mismatched" >&2; exit 1; }
    grep -qx "layout = $layout" "$packdir/pack.toml" || { echo "package-windows: pack $name layout mismatch" >&2; exit 1; }
    grep -qx "status = verified" "$packdir/pack.toml" || { echo "package-windows: pack $name is not verified" >&2; exit 1; }
    dest="$stage/lib/kode/runtimes/$name"
    mkdir -p "$dest"
    cp "$packdir/libkode_rt.a" "$packdir/pack.toml" "$packdir/sha256.archives" "$dest/"
    [ ! -d "$packdir/sysroot" ] || cp -R "$packdir/sysroot" "$dest/sysroot"
    shipped=$((shipped + 1))
  done
  [ "$shipped" -gt 0 ] || { echo "package-windows: --packs had no packs" >&2; exit 1; }
fi

cat > "$stage/VERSION" <<VERSION
kode $version
llvm 21.1.0 (X86, AArch64; no clang)
lld 21.1.0
runtime abi $abi
layout $layout
VERSION

# Checksums for every file except the checksum file itself.
(
  cd "$stage"
  find . -type f ! -name SHA256SUMS | sort | while read -r f; do
    if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$f"; else sha256sum "$f"; fi
  done
) > "$stage/SHA256SUMS"
[ -s "$stage/SHA256SUMS" ] || { echo "package-windows: wrote no checksums" >&2; exit 1; }

# Zip. 7z exists on GitHub Windows runners; zip is common on Unix; PowerShell is
# the last resort.
rm -f "$output"
if command -v 7z >/dev/null 2>&1; then
  ( cd "$stage" && 7z a -tzip -bso0 -bsp0 "$(cd "$(dirname "$output")" && pwd)/$(basename "$output")" . >/dev/null )
elif command -v zip >/dev/null 2>&1; then
  ( cd "$stage" && zip -qr "$(cd "$(dirname "$output")" && pwd)/$(basename "$output")" . )
elif command -v powershell >/dev/null 2>&1; then
  powershell -NoProfile -Command "Compress-Archive -Path '$stage/*' -DestinationPath '$output' -Force"
else
  echo "package-windows: need 7z, zip or powershell to create the archive" >&2
  exit 1
fi

echo "package-windows: $output ($(wc -c < "$output") bytes)"
echo "  compiler:  $(wc -c < "$stage/bin/kode.exe") bytes"
echo "  codegen:   $(wc -c < "$stage/bin/kode-codegen.exe") bytes"
echo "  lld:       $(wc -c < "$stage/bin/lld-link.exe") bytes"
echo "  dlls:      $found_dll"
