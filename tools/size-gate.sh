#!/bin/sh
# Report the size of every shipped artifact and fail when one crosses its budget.
#
#   tools/size-gate.sh [--compiler <kode>] [--native-sdk <dir>]
#                      [--all-packs-sdk <dir>] [--packs <dir>]
#
# The native install and the all-packs install are measured separately: a pack is
# an optional download, and a large pack must never hide behind a small compiler.
#
# Budgets are bytes, read from the environment so that raising one is a visible,
# reviewable change rather than a silent drift:
#
#   KODE_MAX_COMPILER_BYTES      default  15000000  (15 MB, v0.4 target)
#   KODE_MAX_NATIVE_SDK_BYTES    default 104857600  (100 MiB)
#   KODE_MAX_SDK_COMPRESSED      default  31457280  (30 MiB, gzip -9 of the tree)
#   KODE_MAX_PACK_BYTES          optional; per installed pack
#
# Exit status is 1 when any measurement is over budget, so this can gate a release.
set -eu

compiler=
native=
allpacks=
packs=

usage() {
  cat <<'USAGE'
tools/size-gate.sh [--compiler <kode>] [--native-sdk <dir>] [--all-packs-sdk <dir>]
                   [--packs <dir>]
USAGE
}

while [ $# -gt 0 ]; do
  case $1 in
    --compiler) compiler=${2:?--compiler needs a path}; shift 2 ;;
    --native-sdk) native=${2:?--native-sdk needs a directory}; shift 2 ;;
    --all-packs-sdk) allpacks=${2:?--all-packs-sdk needs a directory}; shift 2 ;;
    --packs) packs=${2:?--packs needs a directory}; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) printf 'size-gate: unknown argument %s\n' "$1" >&2; usage >&2; exit 2 ;;
  esac
done

if [ -z "$compiler$native$allpacks$packs" ]; then
  usage >&2
  exit 2
fi

max_compiler=${KODE_MAX_COMPILER_BYTES:-15000000}
max_native=${KODE_MAX_NATIVE_SDK_BYTES:-104857600}
max_compressed=${KODE_MAX_SDK_COMPRESSED:-31457280}
max_pack=${KODE_MAX_PACK_BYTES:-0}

failures=0


# Human-readable size for one byte count: 14779944 -> "14.1 MiB".
pretty() {
  awk -v b="$1" 'BEGIN {
    split("B KiB MiB GiB", unit, " ");
    i = 1;
    while (b >= 1024 && i < 4) { b /= 1024; i++ }
    printf (i == 1 ? "%d %s" : "%.1f %s"), b, unit[i]
  }'
}

# Report one measurement. $1 name, $2 bytes, $3 budget (0 = report only).
measure() {
  name=$1
  bytes=$2
  limit=$3

  if [ "$limit" -gt 0 ] && [ "$bytes" -gt "$limit" ]; then
    verdict="FAIL over $(pretty "$limit")"
    failures=$((failures + 1))
  elif [ "$limit" -gt 0 ]; then
    verdict="ok   budget $(pretty "$limit")"
  else
    verdict="ok   reported only"
  fi

  printf '%-28s %12s  %s\n' "$name" "$(pretty "$bytes")" "$verdict"
}

# Bytes on disk of a file or a tree, symlinks counted once.
size_of() {
  if [ -f "$1" ]; then
    wc -c < "$1" | tr -d ' '
  else
    # `wc -c` on several files prints a "total" line of its own; summing that line
    # too doubled every directory measurement.
    find "$1" -type f -exec wc -c {} + |
      awk '$2 != "total" { total += $1 } END { print total + 0 }'
  fi
}

# gzip -9 size of a tree, which is what a user actually downloads.
compressed_size_of() {
  parent=$(dirname "$1")
  name=$(basename "$1")
  tar -C "$parent" -cf - "$name" | gzip -9 -c | wc -c | tr -d ' '
}

if [ -n "$compiler" ]; then
  measure "compiler (kode)" "$(size_of "$compiler")" "$max_compiler"
fi

if [ -n "$native" ]; then
  measure "native SDK" "$(size_of "$native")" "$max_native"
  measure "native SDK, gzip -9" "$(compressed_size_of "$native")" "$max_compressed"
fi

if [ -n "$allpacks" ]; then
  measure "SDK with all packs" "$(size_of "$allpacks")" 0
  measure "all packs, gzip -9" "$(compressed_size_of "$allpacks")" 0
fi

if [ -n "$packs" ]; then
  for pack in "$packs"/*; do
    [ -d "$pack" ] || continue
    measure "pack $(basename "$pack")" "$(size_of "$pack")" "$max_pack"
  done
fi

if [ "$failures" -gt 0 ]; then
  printf '\nsize-gate: %d artifact(s) over budget\n' "$failures" >&2
  exit 1
fi

printf '\nsize-gate: every measured artifact is inside its budget\n'
