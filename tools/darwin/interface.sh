#!/bin/sh
# Generate a Darwin `libSystem.tbd` from the symbols Kode's runtime imports.
#
#   tools/darwin/interface.sh --runtime <libkode_rt.a> --lld <ld64.lld> --out <dir>
#                             [--probe <object.o> ...] [--arch arm64] [--min 11.0]
#
# Why this exists: the SDK a macOS machine already has is not redistributable, so
# a Kode installation either reads Apple's stubs from that SDK (the default path,
# `kode-toolchain`'s `sysroot` module) or links against a stub built from the
# imports Kode's own runtime reaches. This script builds the second, for people
# who want a build that does not depend on an installed Xcode/CLT.
#
# Two facts decide whether LLD 21 accepts the file, and both were found by reading
# `llvm/lib/TextAPI/TextStub.cpp` rather than by editing YAML until it worked:
#
#   1. `TextAPIReader::canRead` rejects anything whose trimmed buffer does not
#      *end with the three characters* `...`. Apple's stubs end with a YAML
#      document-end marker; without it LLD reports "unsupported file type",
#      which is what the earlier hand-written stubs here ran into.
#   2. LLD requires `dyld_stub_binder` from libSystem for lazy binding. A stub
#      without it fails with "undefined symbol: dyld_stub_binder" even when every
#      other symbol is present.
#
# The symbol set is derived by fixpoint: link a probe object against the stub,
# read every `undefined symbol: _x` LLD reports, add them, repeat. That keeps
# resolution strict — nothing is resolved by `-undefined dynamic_lookup`, and an
# import the stub does not list still fails the link.
#
# Provenance: the file this writes is generated from Kode's own binary, not
# copied from Apple's SDK, so it carries no Apple licence. It describes the
# symbols Kode imports from a library that exists on the machine it links on; it
# is not a copy of that library and does not ship one.
#
# Distribution status: usable to link Kode programs on a machine that has the
# real /usr/lib/libSystem.B.dylib at run time, which every macOS has. It is NOT
# used by default and it is not shipped in the SDK: the default path reads the
# installed SDK, which is exact by construction. See docs/guides/toolchain.md.
set -eu

runtime=""
lld=""
out=""
arch="arm64"
min="11.0"
probes=""

usage() {
  cat <<'USAGE'
tools/darwin/interface.sh --runtime <libkode_rt.a> --lld <path/ld64.lld> --out <dir>
                          [--probe <object.o> ...] [--arch arm64] [--min 11.0]

  --runtime  the runtime archive whose imports the stub must describe
  --lld      bundled ld64.lld, used to discover imports
  --out      directory to write usr/lib/libSystem.tbd into
  --probe    object file to link while discovering imports (repeatable);
             without one, imports are read from the archive with nm -u
  --arch     arm64 (default) or x86_64
  --min      minimum macOS version recorded in the platform triple
USAGE
}

while [ $# -gt 0 ]; do
  case "$1" in
    --runtime) runtime="$2"; shift 2 ;;
    --lld) lld="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    --arch) arch="$2"; shift 2 ;;
    --min) min="$2"; shift 2 ;;
    --probe) probes="$probes $2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "interface.sh: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

[ -n "$runtime" ] || { echo "interface.sh: --runtime is required" >&2; exit 2; }
[ -f "$runtime" ] || { echo "interface.sh: no archive at $runtime" >&2; exit 1; }
[ -n "$out" ] || { echo "interface.sh: --out is required" >&2; exit 2; }
mkdir -p "$out/usr/lib"
stub="$out/usr/lib/libSystem.tbd"
syms="$out/symbols.txt"

# dyld_stub_binder is not an import of Kode's; LLD demands it of libSystem for
# lazy binding, so a stub without it cannot link anything.
printf 'dyld_stub_binder\n' > "$syms"

write_stub() {
  {
    echo '--- !tapi-tbd'
    echo 'tbd-version: 4'
    echo "targets: [ $arch-macos ]"
    echo 'install-name: /usr/lib/libSystem.B.dylib'
    echo 'current-version: 1311.100.3'
    echo 'exports:'
    echo "  - targets: [ $arch-macos ]"
    printf '    symbols: ['
    sort -u "$syms" | grep -v '^$' | paste -sd, - | sed 's/,/, /g'
    echo ']'
    echo '...'   # TextAPIReader::canRead requires the file to end with this
  } > "$stub"
}

write_stub

if [ -z "$probes" ]; then
  # No object to link: every undefined symbol in the archive is a candidate. This
  # over-describes the interface (it can list imports no program reaches), which
  # makes the stub more permissive than a harvested one, never less.
  nm -u "$runtime" 2>/dev/null | awk '{print $NF}' | grep '^_' | sort -u > "$syms.add" || true
  if [ -s "$syms.add" ]; then
    cat "$syms.add" >> "$syms"
    write_stub
  fi
  echo "interface.sh: wrote $stub from $(sort -u "$syms" | grep -c .) nm symbols"
  exit 0
fi

[ -n "$lld" ] || { echo "interface.sh: --lld is needed to harvest from a probe object" >&2; exit 2; }
[ -x "$lld" ] || { echo "interface.sh: $lld is not executable" >&2; exit 1; }

i=0
while [ "$i" -lt 12 ]; do
  i=$((i + 1))
  write_stub
  missing=""
  for probe in $probes; do
    log="$out/link-$i.log"
    if "$lld" -arch "$arch" -platform_version macos "$min" "$min" -syslibroot "$out" \
         -o "$out/probe.out" "$probe" "$runtime" -lSystem > "$log" 2>&1 || [ -f "$out/probe.out" ]; then
      if [ -f "$out/probe.out" ]; then
        rm -f "$out/probe.out"
        continue
      fi
    fi
    found=$(sed -n 's/^ld64\.lld: error: undefined symbol: \(.*\)$/\1/p' "$log" | grep -v '^$' | sort -u || true)
    missing="$missing
$found"
  done
  missing=$(printf '%s\n' "$missing" | grep -v '^$' | sort -u || true)
  count=$(printf '%s\n' "$missing" | grep -c . || true)
  if [ "${count:-0}" -eq 0 ]; then
    echo "interface.sh: linked every probe after $((i - 1)) pass(es), $(sort -u "$syms" | grep -c .) symbols"
    rm -f "$out"/link-*.log
    exit 0
  fi
  printf '%s\n' "$missing" >> "$syms"
done

echo "interface.sh: gave up after $i passes with $count symbol(s) still missing:" >&2
printf '%s\n' "$missing" | head -10 >&2
exit 1
