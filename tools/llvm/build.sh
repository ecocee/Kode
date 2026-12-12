#!/bin/sh
# Build the LLVM and LLD that Kode ships, from a pinned, verified source archive.
#
#   tools/llvm/build.sh [work-dir] [jobs]
#
# Nothing is installed system-wide: the source, the build tree and the result all
# live under `work-dir` (default: $KODE_LLVM_WORK or ~/.cache/kode/llvm). A clean
# checkout plus this script reproduces the toolchain bit for bit.
#
# What is built, and what is deliberately not:
#   X86 and AArch64 backends only        no MIPS, PowerPC, WebAssembly, RISC-V …
#   the IR parser, verifier, passes      everything Kode's IR needs
#   native object emission               X86/AArch64 asm printers
#   LLD, sharing the same LLVM library   Mach-O, ELF and PE/COFF
#   no Clang, no LLDB, no MLIR, no tools, no docs, no examples, no tests
#
# Sizes measured on macOS arm64 (see docs/guides/toolchain.md): libLLVM.dylib 69.3 MB
# before stripping, 59.4 MB after; lld 5.2 MB. A full build is about 35 minutes at
# -j8 on 10 cores.
set -eu

here=$(dirname "$0")
. "$here/pins.env"

work=${1:-${KODE_LLVM_WORK:-$HOME/.cache/kode/llvm}}
jobs=${2:-$( (sysctl -n hw.ncpu 2>/dev/null || nproc 2>/dev/null || echo 4) )}
mkdir -p "$work"
cd "$work"

archive="llvm-project-$LLVM_VERSION.src.tar.xz"
if [ ! -f "$archive" ]; then
  url="https://github.com/llvm/llvm-project/releases/download/llvmorg-$LLVM_VERSION/$archive"
  echo "downloading $url"
  curl -fsSL -o "$archive.part" "$url"
  mv "$archive.part" "$archive"
fi

# Integrity before extraction, not after: a corrupted or substituted archive must
# never become a binary that users' programs are linked by.
actual=$(shasum -a 256 "$archive" 2>/dev/null | cut -d' ' -f1 || sha256sum "$archive" | cut -d' ' -f1)
if [ "$actual" != "$LLVM_SHA256" ]; then
  echo "build.sh: $archive hashes to $actual, expected $LLVM_SHA256" >&2
  echo "build.sh: refusing to build from an archive that is not the pinned one" >&2
  exit 1
fi
echo "verified $archive ($LLVM_SHA256)"

if [ ! -d "llvm-project-$LLVM_VERSION.src" ]; then
  tar -xf "$archive"
fi

cmake -S "llvm-project-$LLVM_VERSION.src/llvm" -B build -G "Unix Makefiles" \
  -DCMAKE_BUILD_TYPE=Release \
  -DLLVM_ENABLE_PROJECTS=lld \
  -DLLVM_TARGETS_TO_BUILD="X86;AArch64" \
  -DLLVM_BUILD_TOOLS=OFF \
  -DLLVM_INCLUDE_TESTS=OFF -DLLVM_INCLUDE_EXAMPLES=OFF -DLLVM_INCLUDE_DOCS=OFF \
  -DLLVM_INCLUDE_BENCHMARKS=OFF -DLLVM_INCLUDE_UTILS=OFF \
  -DLLVM_ENABLE_ASSERTIONS=OFF -DLLVM_ENABLE_BINDINGS=OFF \
  -DLLVM_ENABLE_TERMINFO=OFF -DLLVM_ENABLE_ZLIB=OFF -DLLVM_ENABLE_ZSTD=OFF \
  -DLLVM_ENABLE_LIBXML2=OFF -DLLVM_ENABLE_LIBEDIT=OFF -DLLVM_ENABLE_FFI=OFF \
  -DLLVM_OPTIMIZED_TABLEGEN=ON \
  -DLLVM_BUILD_LLVM_DYLIB=ON -DLLVM_LINK_LLVM_DYLIB=ON

cmake --build build -j "$jobs"

# Strip the debug and symbol tables the install never needs. Measured: 72,707,136
# -> 62,324,264 bytes on macOS arm64, and `kode-codegen` plus LLD still work.
strip_tool=$(command -v strip || true)
if [ -n "$strip_tool" ] && [ -f build/lib/libLLVM.dylib ]; then
  "$strip_tool" -x build/lib/libLLVM.dylib
fi

echo
echo "llvm: $work/build/lib/libLLVM.dylib ($(wc -c < build/lib/libLLVM.dylib) bytes)"
echo "lld:  $work/build/bin/lld ($(wc -c < build/bin/lld) bytes)"
echo
echo "next: tools/kode-codegen/build.sh $work/build"
echo "      tools/sdk/package.sh --llvm $work/build --kode target/release/kode"
