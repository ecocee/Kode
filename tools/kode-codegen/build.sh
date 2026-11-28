#!/bin/sh
# Build `kode-codegen` against a built LLVM. Nothing here is a build dependency of
# the Rust workspace: the compiler finds the binary at run time (`kode-toolchain`),
# so a checkout without LLVM still builds and still works through the system
# toolchain.
#
#   tools/kode-codegen/build.sh [llvm-build-dir] [cc]
#
# `llvm-build-dir` is the cmake build tree that tools/llvm/build.sh produces. Its
# `include/` has the generated headers and the source tree beside it has the
# `llvm-c/` ones, so both are on the include path.
set -eu

here=$(dirname "$0")
prefix=${1:-${KODE_LLVM_PREFIX:-/usr/local}}
cc=${2:-${CC:-cc}}

libdir="$prefix/lib"
if [ ! -d "$libdir" ]; then
  echo "build.sh: $libdir does not exist; run tools/llvm/build.sh first" >&2
  exit 1
fi

includes="-I$prefix/include"
# The C API headers are not copied into the build tree; they stay in the source.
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

# The library is unversioned (`libLLVM.so`, not `libLLVM-21.so`), and an rpath is
# written in so the tool runs from an installation without LD_LIBRARY_PATH.
# shellcheck disable=SC2086
"$cc" -O2 -o "$here/kode-codegen" "$here/kode-codegen.c" \
  $includes -L"$libdir" -lLLVM -Wl,-rpath,"$libdir"

echo "built $here/kode-codegen"
"$here/kode-codegen" --version
