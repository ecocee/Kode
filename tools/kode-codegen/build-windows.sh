#!/bin/sh
# Build kode-codegen.exe against the Windows LLVM build from
# tools/llvm/build-windows.sh.
#
#   tools/kode-codegen/build-windows.sh [llvm-build-dir] [cc]
#
# UNVALIDATED on a real Windows runner; called by the gated release job.
set -eu

here=$(dirname "$0")
prefix=${1:-${KODE_LLVM_WIN:-$HOME/.cache/kode/llvm/build-win}}
cc=${2:-${CC:-gcc}}

libdir="$prefix/lib"
if [ ! -d "$libdir" ]; then
  echo "build-windows: $libdir does not exist; run tools/llvm/build-windows.sh first" >&2
  exit 1
fi

includes="-I$prefix/include"
for candidate in \
  "$prefix/../llvm-project-21.1.0.src/llvm/include" \
  "$(dirname "$prefix")/llvm-project-21.1.0.src/llvm/include"; do
  if [ -d "$candidate" ]; then
    includes="$includes -I$candidate"
  fi
done
if [ -n "${KODE_LLVM_SRC:-}" ]; then
  includes="$includes -I$KODE_LLVM_SRC/llvm/include"
fi

# The MinGW import library for the C API shared library is libLLVM-C.dll.a.
# shellcheck disable=SC2086
"$cc" -O2 -o "$here/kode-codegen.exe" "$here/kode-codegen.c" \
  $includes -L"$libdir" -lLLVM-C

echo "built $here/kode-codegen.exe"
