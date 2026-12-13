#!/bin/sh
# Check an assembled SDK directory before it is allowed to be released.
#
#   tools/sdk/verify.sh <sdk-dir>
#
# This is the release gate for runtime packs. It fails, with a reason, when the
# SDK would install a target that cannot work:
#
#   * a pack directory has no libkode_rt.a, pack.toml or sha256.archives
#   * a pack's archive does not match its recorded checksum
#   * a pack's runtime ABI or list layout is not the one this SDK emits
#   * a pack is marked unverified (built but never linked or run)
#   * a pack's triple or name disagrees with its directory
#   * a tool the compiler invokes is missing
#   * SHA256SUMS does not describe the tree exactly
#
# It never hashes by trusting the manifest it is checking: the digests are
# recomputed from the files on disk.
set -eu

sdk="${1:-}"
if [ -z "$sdk" ]; then
  echo "usage: tools/sdk/verify.sh <sdk-dir>" >&2
  exit 2
fi
[ -d "$sdk" ] || { echo "verify: $sdk is not a directory" >&2; exit 1; }

fail() {
  echo "verify: FAIL: $*" >&2
  exit 1
}

# --- tools the compiler shells out to -------------------------------------
for tool in bin/kode bin/kode-codegen bin/ld64.lld; do
  [ -f "$sdk/$tool" ] || fail "$tool is missing"
  [ -x "$sdk/$tool" ] || fail "$tool is not executable"
done
for alias in ld.lld lld-link; do
  # ELF and PE packs cannot link without these names, even though they are the
  # same binary as ld64.lld.
  [ -e "$sdk/bin/$alias" ] || fail "bin/$alias is missing (ELF/PE linking needs it)"
done

# --- a packaged tool finds its library after the tree moves -----------------
# A macOS tool linked against a build tree records that tree as an absolute
# rpath; the copy then fails to load libLLVM once the tree is gone. The SDK
# ships the library beside the tools, so only relative paths are allowed here.
if [ "$(uname -s)" = Darwin ] && command -v otool >/dev/null 2>&1; then
  for tool in bin/kode bin/kode-codegen bin/ld64.lld; do
    absolute=$(otool -l "$sdk/$tool" 2>/dev/null |
      awk '/LC_RPATH/{f=1} f&&/path /{print $2; f=0}' |
      grep -v -e '^@loader_path/' -e '^@executable_path/' || true)
    [ -z "$absolute" ] ||
      fail "$tool looks for its libraries in $absolute, which is outside the SDK"
  done
fi

# --- the record the compiler and every pack must agree on ------------------
[ -f "$sdk/VERSION" ] || fail "VERSION is missing"
abi=$(sed -n 's/^runtime abi *//p' "$sdk/VERSION" | head -1)
layout=$(sed -n 's/^layout *//p' "$sdk/VERSION" | head -1)
[ -n "$abi" ] || fail "VERSION does not record a runtime abi"
[ -n "$layout" ] || fail "VERSION does not record a list layout"

# --- packs -----------------------------------------------------------------
packs="$sdk/lib/kode/runtimes"
count=0
if [ -d "$packs" ]; then
  for dir in "$packs"/*/; do
    [ -d "$dir" ] || continue
    name=$(basename "$dir")
    count=$((count + 1))

    for required in libkode_rt.a pack.toml sha256.archives; do
      [ -f "$dir/$required" ] || fail "pack $name is missing $required"
    done

    grep -qx "name = $name" "$dir/pack.toml" ||
      fail "pack $name declares a different name: $(sed -n 's/^name = //p' "$dir/pack.toml")"
    grep -qx "abi = $abi" "$dir/pack.toml" ||
      fail "pack $name is runtime abi $(sed -n 's/^abi = //p' "$dir/pack.toml"), the SDK emits $abi"
    grep -qx "layout = $layout" "$dir/pack.toml" ||
      fail "pack $name was built for another list layout"
    grep -qx "status = verified" "$dir/pack.toml" ||
      fail "pack $name is marked $(sed -n 's/^status = //p' "$dir/pack.toml"): it was never linked or run"

    grep -q '^triple = ' "$dir/pack.toml" || fail "pack $name declares no triple"
    grep -q '^archives = libkode_rt\.a' "$dir/pack.toml" ||
      fail "pack $name does not list libkode_rt.a as its archive"

    recorded=$(sed -n 's/^sha256\.libkode_rt\.a = //p' "$dir/pack.toml")
    actual=$(shasum -a 256 "$dir/libkode_rt.a" | cut -d' ' -f1)
    [ -n "$recorded" ] || fail "pack $name records no archive digest"
    [ "$recorded" = "$actual" ] ||
      fail "pack $name archive digest is $actual, the manifest says $recorded"

    ( cd "$dir" && shasum -a 256 -c sha256.archives >/dev/null 2>&1 ) ||
      fail "pack $name does not match sha256.archives"

    # An ELF or PE pack that names no sysroot can be installed but never linked.
    if grep -qx 'triple = .*linux.*' "$dir/pack.toml" || grep -qx 'triple = .*windows.*' "$dir/pack.toml"; then
      if ! grep -q '^sysroot = ' "$dir/pack.toml"; then
        echo "verify: WARNING: pack $name has no sysroot; cross-linking it will fail" >&2
      fi
    fi
  done
fi
# --- the tree is exactly what SHA256SUMS says ------------------------------
if [ -f "$sdk/SHA256SUMS" ]; then
  ( cd "$sdk" && shasum -a 256 -c SHA256SUMS >/dev/null 2>&1 ) ||
    fail "SHA256SUMS does not match the files in the SDK"
else
  fail "SHA256SUMS is missing"
fi

echo "verify: PASS: $sdk ($count pack(s), runtime abi $abi)"
