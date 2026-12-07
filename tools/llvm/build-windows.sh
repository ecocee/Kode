#!/bin/sh
# Build the minimal LLVM + LLD that the Windows managed SDK ships, from the
# pinned, verified source archive.
#
#   tools/llvm/build-windows.sh [work-dir] [jobs]
#
# Produces, under <work-dir>/build-win:
#   bin/*.dll          the LLVM C API shared library (LLVM-C.dll)
#   bin/lld-link.exe   the PE linker
#   include/           headers kode-codegen.exe compiles against
#
# This is the Windows counterpart to tools/llvm/build.sh. It is written for a
# MinGW toolchain (the same one that builds kode.exe and the runtime pack) so
# the import library is MinGW-compatible. It is UNVALIDATED on a real Windows
# runner; the release job that calls it is gated behind KODE_SDK_READY.
set -eu

here=$(dirname "$0")
. "$here/pins.env"

work=${1:-${KODE_LLVM_WORK:-$HOME/.cache/kode/llvm}}
jobs=${2:-$( (nproc 2>/dev/null || echo 4) )}
out="$work/build-win"
mkdir -p "$work"
cd "$work"

archive="llvm-project-$LLVM_VERSION.src.tar.xz"
if [ ! -f "$archive" ]; then
  url="https://github.com/llvm/llvm-project/releases/download/llvmorg-$LLVM_VERSION/$archive"
  echo "downloading $url"
  curl -fsSL -o "$archive.part" "$url"
  mv "$archive.part" "$archive"
fi
actual=$(sha256sum "$archive" | cut -d' ' -f1)
if [ "$actual" != "$LLVM_SHA256" ]; then
  echo "build-windows: $archive hashes to $actual, expected $LLVM_SHA256" >&2
  exit 1
fi
echo "verified $archive ($LLVM_SHA256)"

if [ ! -d "llvm-project-$LLVM_VERSION.src" ]; then
  tar -xf "$archive"
fi

# A MinGW build keeps one ABI across kode.exe, kode-codegen.exe and LLD. Ninja
# is what GitHub's Windows runners carry; Unix Makefiles works as a fallback.
generator=Ninja
command -v ninja >/dev/null 2>&1 || generator="MinGW Makefiles"
cmake -S "llvm-project-$LLVM_VERSION.src/llvm" -B "$out" -G "$generator" \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_C_COMPILER=gcc -DCMAKE_CXX_COMPILER=g++ \
  -DLLVM_ENABLE_PROJECTS=lld \
  -DLLVM_TARGETS_TO_BUILD="X86;AArch64" \
  -DLLVM_BUILD_TOOLS=OFF \
  -DLLVM_INCLUDE_TESTS=OFF -DLLVM_INCLUDE_EXAMPLES=OFF -DLLVM_INCLUDE_DOCS=OFF \
  -DLLVM_INCLUDE_BENCHMARKS=OFF -DLLVM_INCLUDE_UTILS=OFF \
  -DLLVM_ENABLE_ASSERTIONS=OFF -DLLVM_ENABLE_BINDINGS=OFF \
  -DLLVM_ENABLE_TERMINFO=OFF -DLLVM_ENABLE_ZLIB=OFF -DLLVM_ENABLE_ZSTD=OFF \
  -DLLVM_ENABLE_LIBXML2=OFF -DLLVM_ENABLE_LIBEDIT=OFF -DLLVM_ENABLE_FFI=OFF \
  -DLLVM_OPTIMIZED_TABLEGEN=ON \
  -DLLVM_BUILD_LLVM_C_DYLIB=ON -DLLVM_LINK_LLVM_DYLIB=ON

cmake --build "$out" -j "$jobs"

echo
echo "windows llvm: $out"
ls -l "$out"/bin/*.dll "$out"/bin/lld-link.exe 2>/dev/null || {
  echo "build-windows: expected bin/*.dll and bin/lld-link.exe were not produced" >&2
  exit 1
}
