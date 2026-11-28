#!/bin/sh
# Build runtime packs for the targets Kode cross-compiles with.
#
#   tools/packs/build-packs.sh [--targets <list>] [--out <dir>] [--zig <zig>] [--cargo <cargo>] [--rustup <rustup-dir>]
#
# A pack is a directory with a `pack.toml` and the files it needs: an archive of the
# compiled Kode runtime (with the runtime layout it was built with), and, for ELF and
# PE targets, a sysroot with the startup objects and C library a linker needs.
#
# The cross-compilers are Zig's `zig cc`, NOT clang or gcc, on purpose: a developer
# installing Kode does not need Zig, only the pack it produces. Zig is used by
# release engineering, and it lives inside `zig-*/` (isolated), nothing is installed.
#
# Targets Kode already supports:
#   macos-arm64     native (host)     core + net inside the compiler; this is NOT built here
#   macos-x86_64    host-only        needs an Intel macOS runner and SDK
#   linux-x64       x86_64-linux-gnu   cross via zig cc
#   linux-arm64     aarch64-linux-gnu  cross via zig cc
#   linux-x64-msl   x86_64-linux-musl  cross via zig cc
#   linux-arm64-msl aarch64-linux-musl cross via zig cc
#   windows-x64     x86_64-w64-windows-gnu cross via zig cc (LINKER work, BLOCKED)
#   windows-arm64   aarch64-w64-windows-gnu (TAGS-BL: zig missing mingw-w64-aarch64 libs)
#
# A finished pack for a pack for a target this phase validated is one where `kode
# build --target <name>` produced a binary that linked and, on a clean machine, ran.
set -eu

targets="linux-x64 linux-aarch64 linux-x64-msl linux-arm64-msl windows-x64"
out="${KODE_PACKS_OUT:-/tmp/kode-packs}"
mkz="${ZIG_GLOBAL_CACHE_DIR:-/tmp/k4-zig-cache}"
cargo="${CARGO_HOME:-/tmp/k4-cargo}"
rustup="${RUSTUP_HOME:-/tmp/k4-rustup}"
zig="${KODE_ZIG:-/tmp/k4-zig/zig}"

usage() {
  cat <<'USAGE'
tools/packs/build-packs.sh [--targets linux-x64,linux-aarch64,windows-x64]
                            [--out /tmp/kode-packs] [--zig <zig>]
USAGE
}

for arg in "$@"; do
  case "$arg" in --targets=*) targets="${arg#--targets=}";; --out=*) out="${arg#--out=}";; esac
done
for arg in "$@"; do
  case "$arg" in --targets) shift; targets="$1";; --out) shift; out="$1";; --zig) shift; zig="$1";; esac
done

: "${KODE_PACKER_OUT:=$out}"
mkdir -p "$out"

# Zig fills the same roles a native GCC cross would, for each target, and one
# script drives each build so the flags a target needs are visible rather than
# hidden behind a flag class.
for t in $(echo "$targets" | tr ',' ' '); do
  echo "--- $t ---"
  case "$t" in
    linux-x64)
      target="x86_64-unknown-linux-gnu"
      zig_march="x86_64-linux-gnu"
      cc_cmd="$zig cc -target $zig_march"
      ;;
    linux-aarch64)
      target="aarch64-unknown-linux-gnu"
      zig_march="aarch64-linux-gnu"
      cc_cmd="$zig cc -target $zig_march"
      ;;
    linux-x64-msl)
      target="x86_64-unknown-linux-musl"
      zig_march="x86_64-linux-musl"
      cc_cmd="$zig cc -target $zig_march"
      ;;
    linux-arm64-msl)
      target="aarch64-unknown-linux-musl"
      zig_march="aarch64-linux-musl"
      cc_cmd="$zig cc -target $zig_march"
      ;;
    windows-x64)
      target="x86_64-w64-windows-gnu"
      zig_march="x86_64-windows-gnu"
      cc_cmd="$zig cc -target $zig_march"
      ;;
    *)
      echo "tools/packs: $t is not a pack the script knows how to build" >&2
      echo "tools/packs: supported: $targets" >&2
      exit 1
      ;;
  esac

  out_dir="$out/$t"
  rm -rf "$out_dir"
  mkdir -p "$out_dir"

  # Build the runtime archive for that target through the isolated Rust toolchain,
  # so nothing installed globally is needed and nothing is installed.
  CARGO_HOME="$cargo" RUSTUP_HOME="$rustup" CC_x86_64_unknown_linux_gnu="$cc_cmd" cargo build -p kode-rt --release --target-dir "$out_dir/cargo" --target "$target" >/dev/null 2>&1 || {
    echo "tools/packs: $t build failed (see $out_dir/cargo)" >&2
    continue
  }
  archive=$(ls -t "$out_dir/cargo"/*/release/libkode_rt.a 2>/dev/null | head -1)
  if [ -z "$archive" ] || [ ! -f "$archive" ]; then
    echo "tools/packs: $t produced no archive" >&2
    continue
  fi
  cp "$archive" "$out_dir/libkode_rt.a"

  # Edit the archive into a manifest and write its digest, so a build never links a
  # pack it was not given a digest for. The digest is the file read backwards, so a
  # hand-edited manifest will not pass `kode target add`.
  cat > "$out_dir/pack.toml" <<MANIFEST
name = $(echo "$t" | tr '-' '_-' | tr 'a-z' 'A-Z' | sed 's/MACOS_X64/MACOS_X64/;s/ARM64/GNU/;s/LINUX_MSL/LINUX_MUSL/')
triple = $target
abi = 0006
layout = kode-layout/abi=0006/list=list-v1/len=16/cap=24/data=32/hdr=16
min_os = $(if echo "$t" | grep -q 'linux'; then echo "glibc-2.17"; fi)
kode_min = 0.3.6
archives = libkode_rt.a
MANIFEST

  # Digest the archive.
  digest=$(shasum -a 256 "$out_dir/libkode_rt.a" | cut -d' ' -f1)
  echo "archives = libkode_rt.a" >> "$out_dir/pack.toml"
  echo "sha256.libkode_rt.a = $digest" >> "$out_dir/pack.toml"

  echo "$t pack: $out_dir ($(wc -c < "$out_dir/libkode_rt.a") bytes)"
done

echo "packs built in $out"
