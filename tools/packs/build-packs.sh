#!/bin/sh
# Build runtime packs for the targets Kode cross-compiles with.
#
#   tools/packs/build-packs.sh [--targets <list>] [--out <dir>] [--zig <zig>]
#
# A pack is a directory with a `pack.toml`, the runtime archive it names, and a
# `sha256.archives` list. Installing one copies it into
# `lib/kode/runtimes/<name>` after the manifest and every digest have been
# checked.
#
# The cross-compilers are Zig's `zig cc`, never clang or gcc, and only at release
# time: a developer installing Kode gets the pack, not Zig. Nothing is installed
# outside `$out`, `$cargo`, `$rustup` and Zig's own cache.
#
# Only targets this phase actually links and runs are built by default. A target
# whose archive is known not to link is refused unless it is asked for by name,
# and the pack it produces is marked `status = unverified` so the installer will
# not present it as usable.
set -eu

targets="${KODE_PACK_TARGETS:-linux-x86_64 linux-aarch64 linux-x86_64-musl linux-aarch64-musl}"
out="${KODE_PACKS_OUT:-/tmp/kode-packs}"
zig="${KODE_ZIG:-/tmp/k4-zig/zig}"
mingw_sysroot="${KODE_MINGW_SYSROOT:-}"
native=no
cc_path="${KODE_CC:-cc}"
ar_path="${KODE_AR:-ar}"
cargo="${CARGO_HOME:-$HOME/.cargo}"
rustup="${RUSTUP_HOME:-$HOME/.rustup}"
# The compiler's runtime record. package.sh cross-checks every pack against the
# SDK's own VERSION line, so a pack built from another ABI cannot ship.
abi="${KODE_RUNTIME_ABI:-0006}"
layout="${KODE_LAYOUT_TAG:-kode-layout/abi=0006/layout=3/hdr=16/rc=0/kind=8/refmask=16/weakmask=24/weakrc=32/field=40/mask=bitset64/ext=16/list=list-v1/len=16/cap=24/data=32/map=map-v1/mapptr=16}"
kode_min="${KODE_MIN:-0.3.6}"
# LLD used for the link probe that decides whether a pack may be called verified.
lld="${KODE_LLD:-}"

usage() {
  cat <<'USAGE'
tools/packs/build-packs.sh [--targets "linux-x86_64 linux-aarch64 ..."]
                           [--out <dir>] [--zig <zig>] [--mingw-sysroot <dir>]

  --targets         space-separated target names (aliases accepted)
  --out             pack output directory, default /tmp/kode-packs
  --zig             zig binary used as the cross C compiler
  --mingw-sysroot   MinGW-w64 sysroot (x86_64-w64-mingw32 dir) used to build
                    the Windows COFF sysroot; required for a verified windows pack
  --lld             lld used for the link probe; without it no pack is verified
USAGE
}

while [ $# -gt 0 ]; do
  case "$1" in
    --targets) shift; targets="${1:?--targets needs a list}" ;;
    --targets=*) targets="${1#--targets=}" ;;
    --out) shift; out="${1:?--out needs a directory}" ;;
    --out=*) out="${1#--out=}" ;;
    --zig) shift; zig="${1:?--zig needs a path}" ;;
    --zig=*) zig="${1#--zig=}" ;;
    --mingw-sysroot) shift; mingw_sysroot="${1:?--mingw-sysroot needs a path}" ;;
    --mingw-sysroot=*) mingw_sysroot="${1#--mingw-sysroot=}" ;;
    --native) native=yes ;;
    --cc) shift; cc_path="${1:?--cc needs a path}" ;;
    --ar) shift; ar_path="${1:?--ar needs a path}" ;;
    --lld) shift; lld="${1:?--lld needs a path}" ;;
    --lld=*) lld="${1#--lld=}" ;;
    -h|--help) usage; exit 0 ;;
    *) echo "tools/packs: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

[ -x "$zig" ] || { echo "tools/packs: no zig at $zig (set --zig or KODE_ZIG)" >&2; exit 1; }
mkdir -p "$out"

# Canonical name, Rust triple, zig target, and whether the archive is known to
# link. `verified=no` packs are written but marked so nothing will install them.
describe() {
  case "$1" in
    linux-x86_64|linux-x64)
      echo "linux-x86_64 x86_64-unknown-linux-gnu x86_64-linux-gnu glibc-2.17 yes" ;;
    linux-aarch64|linux-arm64)
      echo "linux-aarch64 aarch64-unknown-linux-gnu aarch64-linux-gnu glibc-2.17 yes" ;;
    linux-x86_64-musl|linux-x64-musl)
      echo "linux-x86_64-musl x86_64-unknown-linux-musl x86_64-linux-musl musl-1.2.4 yes" ;;
    linux-aarch64-musl|linux-arm64-musl)
      echo "linux-aarch64-musl aarch64-unknown-linux-musl aarch64-linux-musl musl-1.2.4 yes" ;;
    windows-x86_64|windows-x64)
      # Phase 1 resolved the aws-lc blocker by switching kode-rt to `ring`, so
      # the runtime archive now builds for x86_64-w64-windows-gnu. What is still
      # missing is a COFF sysroot (startup objects + system/import libs) for
      # lld-link; until that is produced the pack stays unverified.
      echo "windows-x86_64 x86_64-w64-windows-gnu x86_64-w64-windows-gnu windows-10 no" ;;
    *)
      return 1 ;;
  esac
}

built=""
for t in $targets; do
  line=$(describe "$t") || {
    echo "tools/packs: $t is not a target this script builds" >&2
    echo "tools/packs: known: linux-x86_64 linux-aarch64 linux-x86_64-musl linux-aarch64-musl windows-x86_64" >&2
    exit 1
  }
  set -- $line
  name=$1; triple=$2; zig_target=$3; min_os=$4; links=$5
  # Rust's target name differs from the MinGW/Kode triple for Windows.
  if [ "$name" = "windows-x86_64" ]; then rust_triple="x86_64-pc-windows-gnu"; else rust_triple="$triple"; fi

  echo "--- $name ($triple) ---"
  out_dir="$out/$name"
  rm -rf "$out_dir"
  mkdir -p "$out_dir"

  # One shim per target: cargo invokes CC_<triple> with flags the target does not
  # understand (e.g. -Wa), so they are dropped before zig sees them.
  shim="$out_dir/cc.sh"
  includes=""
  if [ "$name" = "windows-x86_64" ] && [ -n "$mingw_sysroot" ] && [ -d "$mingw_sysroot/include" ]; then
    includes="-I$mingw_sysroot/include"
  fi
  if [ "$native" = yes ]; then
    cat > "$shim" <<SHIM
#!/bin/sh
out=
for a in "\$@"; do
  case "\$a" in -Wa,*|--target=*) ;; *) out="\$out \$a" ;; esac
done
exec "$cc_path" $includes \$out
SHIM
  else
    cat > "$shim" <<SHIM
#!/bin/sh
out=
for a in "\$@"; do
  case "\$a" in -Wa,*|--target=*) ;; *) out="\$out \$a" ;; esac
done
exec "$zig" cc -target $zig_target -fno-sanitize=undefined $includes \$out
SHIM
  fi
  chmod +x "$shim"
  # The archiver has to be GNU-compatible. aws-lc-sys builds its C with CMake,
  # which hands the archiver its object list through a `@file` argument; the ar
  # that ships with macOS does not understand that, and writes a *valid empty
  # archive* instead. That empty 96-byte archive is why every pack's runtime had
  # no crypto symbols and no networked program could link.
  ar_shim="$out_dir/ar.sh"
  if [ "$native" = yes ]; then
    printf '#!/bin/sh\nexec "%s" "$@"\n' "$ar_path" > "$ar_shim"
  else
    printf '#!/bin/sh\nexec "%s" ar "$@"\n' "$zig" > "$ar_shim"
  fi
  chmod +x "$ar_shim"

  # cc-rs looks the variable up as `CC_<triple>` with hyphens turned into
  # underscores and the triple's own case kept: an uppercased name is ignored and
  # the build then hunts for a `x86_64-linux-gnu-gcc` that is not installed.
  cc_var="CC_$(echo "$triple" | tr '-' '_')"
  ar_var="AR_$(echo "$triple" | tr '-' '_')"

  if ! env CARGO_HOME="$cargo" RUSTUP_HOME="$rustup" "$cc_var=$shim" "TARGET_CC=$shim" \
       "$ar_var=$ar_shim" "CMAKE_AR=$ar_shim" "CMAKE_RANLIB=$ar_shim" \
       cargo build -p kode-rt --release --target-dir "$out_dir/cargo" --target "$rust_triple" \
       >"$out_dir/build.log" 2>&1; then
    echo "tools/packs: $name failed to build; last lines of $out_dir/build.log:" >&2
    tail -15 "$out_dir/build.log" >&2
    exit 1
  fi

  archive=$(ls -t "$out_dir/cargo/$rust_triple/release/libkode_rt.a" 2>/dev/null | head -1 || true)
  [ -n "$archive" ] && [ -f "$archive" ] || {
    echo "tools/packs: $name produced no libkode_rt.a under $out_dir/cargo/$rust_triple/release" >&2
    exit 1
  }
  cp "$archive" "$out_dir/libkode_rt.a"

  # The runtime is not one archive. rustc's `staticlib` output leaves the C parts
  # of its dependencies to `-l static=…`, so a crypto backend's objects (whose
  # symbols every networked program imports) are not in it. With `ring` the C
  # code compiles into the staticlib directly, so this merge is now a no-op;
  # it is retained for any backend that still ships a separate native archive.
  natives=$(find "$out_dir/cargo" -path '*/build/aws-lc-sys/*/out/libaws_lc_*.a' -type f 2>/dev/null | head -5)
  # rustc bundles a native static library into a `staticlib` output when that
  # library is valid, so the merge is only needed when the runtime's own archive
  # has no crypto in it. Merging regardless defines every aws-lc symbol twice.
  if [ -n "$natives" ] && nm -g --defined-only "$out_dir/libkode_rt.a" 2>/dev/null | grep -q 'aws_lc'; then
    natives=""
  fi
  if [ -n "$natives" ]; then
    # `libtool -static` silently produced an empty archive from these ELF members,
    # which is worse than failing: the pack looked built. Appending the members
    # with `ar` keeps them byte-for-byte and rebuilds the index.
    staging="$out_dir/native-members"
    mkdir -p "$staging"
    # shellcheck disable=SC2086
    # The host ar is BSD's, which neither reads the `@file` lists CMake writes nor
    # appends cleanly here; Zig ships llvm-ar, and it is already required.
    for n in $natives; do
      ( cd "$staging" && "$zig" ar x "$n" ) || { echo "tools/packs: cannot unpack $n for $name" >&2; exit 1; }
    done
    cp "$out_dir/libkode_rt.a" "$out_dir/libkode_rt.merged.a"
    if ( cd "$staging" && "$zig" ar q "$out_dir/libkode_rt.merged.a" ./*.o >/dev/null 2>&1 ); then
      "$zig" ar s "$out_dir/libkode_rt.merged.a" 2>/dev/null || true
      if [ "$(wc -c < "$out_dir/libkode_rt.merged.a" | tr -d ' ')" -gt "$(wc -c < "$out_dir/libkode_rt.a" | tr -d ' ')" ]; then
        mv "$out_dir/libkode_rt.merged.a" "$out_dir/libkode_rt.a"
        echo "  merged $(ls "$staging" | grep -c '\.o$') native object(s) into libkode_rt.a"
      else
        echo "tools/packs: merging native objects did not grow the archive for $name" >&2
        exit 1
      fi
    else
      echo "tools/packs: could not merge the native archives for $name" >&2
      exit 1
    fi
    rm -rf "$staging"
  fi

  # Startup objects and the C library. For musl targets rustc ships them in the
  # target's `self-contained` directory (that is how -crt-static works), so a musl
  # pack is self-sufficient without a container or a sysroot download.
  self_dir=$(ls -d "$rustup"/toolchains/*/lib/rustlib/"$triple"/lib/self-contained 2>/dev/null | head -1 || true)
  if [ -n "$self_dir" ] && [ -f "$self_dir/libc.a" ]; then
    mkdir -p "$out_dir/sysroot/usr/lib"
    for f in crt1.o crti.o crtn.o libc.a libunwind.a; do
      [ -f "$self_dir/$f" ] && cp "$self_dir/$f" "$out_dir/sysroot/usr/lib/$f"
    done
    # musl keeps libm and libpthread inside libc.a; every musl distribution still
    # ships empty archives under those names so a command line written for glibc
    # links. An ar header and nothing else is what Alpine's are too.
    for f in libm.a libpthread.a; do
      [ -f "$out_dir/sysroot/usr/lib/$f" ] || printf '!<arch>\n' > "$out_dir/sysroot/usr/lib/$f"
    done
  fi

  # Windows COFF sysroot from a MinGW-w64 installation. The files live under
  # <mingw>/x86_64-w64-mingw32/lib (startup objects + import libs) and the
  # GCC lib dir (libgcc). Copy only what the linker needs.
  if [ "$name" = "windows-x86_64" ] && [ -n "$mingw_sysroot" ] && [ -d "$mingw_sysroot" ]; then
    mingw_lib="$mingw_sysroot/lib"
    gcc_lib=$(ls -d "$mingw_sysroot"/../lib/gcc/x86_64-w64-mingw32/*/ 2>/dev/null | head -1)
    [ -d "$mingw_lib" ] || { echo "tools/packs: no lib dir in $mingw_sysroot" >&2; exit 1; }
    mkdir -p "$out_dir/sysroot/lib"
    # startup object carrying the PE entry point
    for f in crt2.o; do
      [ -f "$mingw_lib/$f" ] && cp "$mingw_lib/$f" "$out_dir/sysroot/lib/$f"
    done
    # MinGW + GCC runtime support
    for f in libmsvcrt.a libmingw32.a libmingwex.a libm.a libpthread.a; do
      [ -f "$mingw_lib/$f" ] && cp "$mingw_lib/$f" "$out_dir/sysroot/lib/$f"
    done
    if [ -n "$gcc_lib" ] && [ -d "$gcc_lib" ]; then
      for f in libgcc.a libgcc_eh.a; do
        [ -f "$gcc_lib/$f" ] && cp "$gcc_lib/$f" "$out_dir/sysroot/lib/$f"
      done
    fi
    # import libraries for the Windows APIs Kode's runtime uses
    for f in libkernel32.a libuser32.a libws2_32.a libadvapi32.a libbcrypt.a \
             libntdll.a libsynchronization.a libuserenv.a; do
      [ -f "$mingw_lib/$f" ] && cp "$mingw_lib/$f" "$out_dir/sysroot/lib/$f"
    done
    echo "  windows sysroot: $(ls "$out_dir/sysroot/lib" | wc -l) files from $mingw_sysroot"
    # License/attribution for the redistributed MinGW runtime.
    src_license=""
    for candidate in "$mingw_sysroot/../../COPYING" \
                     "$(dirname "$(dirname "$mingw_sysroot")")/COPYING" \
                     /opt/homebrew/opt/mingw-w64/COPYING; do
      if [ -f "$candidate" ]; then src_license="$candidate"; break; fi
    done
    if [ -n "$src_license" ]; then
      cp "$src_license" "$out_dir/sysroot/LICENSE-mingw-w64.txt"
    fi
  fi

  rm -f "$shim" "$ar_shim"
  rm -rf "$out_dir/cargo" "$out_dir/build.log"

  # A pack carries libc interfaces and startup objects when they were prepared
  # for it; the manifest then names the directory so the linker gets it. ELF and
  # PE packs need one to link at all.
  sysroot_line=""
  if [ -d "$out_dir/sysroot" ]; then
    sysroot_line="sysroot = sysroot"
  fi

  # `verified` has to mean something. A pack is verified only if its whole archive
  # links: every object pulled in, every import resolved, against the sysroot the
  # pack itself carries. That is the check whose absence let four packs ship as
  # "installed" while none of them could produce a program.
  links=no
  if [ -n "$lld" ] && [ -d "$out_dir/sysroot" ]; then
    probe_dir="$out_dir/probe"
    mkdir -p "$probe_dir"
    printf 'int main(void){return 0;}\n' > "$probe_dir/probe.c"
    probe_ok=no
    if [ "$native" = yes ]; then
      "$cc_path" $includes -c "$probe_dir/probe.c" -o "$probe_dir/probe.o" 2>/dev/null && probe_ok=yes
    else
      "$zig" cc -target "$zig_target" -c "$probe_dir/probe.c" -o "$probe_dir/probe.o" 2>/dev/null && probe_ok=yes
    fi
    if [ "$probe_ok" = yes ]; then
      lib="$out_dir/sysroot/lib"
      if [ "$name" = "windows-x86_64" ]; then
        # PE/COFF probe using lld-link (flavor from argv[0]).
        if "$lld" /out:"$probe_dir/probe.exe" "$lib/crt2.o" "$probe_dir/probe.o" \
             "$out_dir/libkode_rt.a" /libpath:"$lib" \
             libmingw32.a libmingwex.a libgcc.a libgcc_eh.a libmsvcrt.a \
             libkernel32.a libws2_32.a libadvapi32.a libbcrypt.a libntdll.a \
             libsynchronization.a libuserenv.a libm.a \
             > "$probe_dir/link.log" 2>&1; then
          links=yes
        else
          echo "  link probe failed for $name; first lines:" >&2
          sed -n '1,6p' "$probe_dir/link.log" | sed 's/^/    /' >&2
        fi
      else
        syslib="$out_dir/sysroot/usr/lib"
        [ -d "$syslib" ] || syslib="$lib"
        crt_pre=""
        for c in crt1.o crti.o; do [ -f "$syslib/$c" ] && crt_pre="$crt_pre $syslib/$c"; done
        crt_post=""
        for c in crtn.o; do [ -f "$syslib/$c" ] && crt_post="$syslib/$c"; done
        # shellcheck disable=SC2086
        if "$lld" -flavor gnu -o "$probe_dir/probe.out" $crt_pre "$probe_dir/probe.o" \
             --whole-archive "$out_dir/libkode_rt.a" --no-whole-archive $crt_post \
             -static -L "$syslib" -lunwind -lm -lpthread -lc > "$probe_dir/link.log" 2>&1; then
          links=yes
        else
          echo "  link probe failed for $name; first lines:" >&2
          sed -n '1,4p' "$probe_dir/link.log" | sed 's/^/    /' >&2
        fi
      fi
    fi
    rm -rf "$probe_dir"
  fi

  digest=$(shasum -a 256 "$out_dir/libkode_rt.a" | cut -d' ' -f1)
  [ -n "$digest" ] || { echo "tools/packs: could not digest $name" >&2; exit 1; }

  status=verified
  [ "$links" = yes ] || status=unverified

  {
    echo "name = $name"
    echo "triple = $triple"
    echo "abi = $abi"
    echo "layout = $layout"
    echo "min_os = $min_os"
    echo "kode_min = $kode_min"
    echo "status = $status"
    echo "archives = libkode_rt.a"
    [ -n "$sysroot_line" ] && echo "$sysroot_line"
    echo "sha256.libkode_rt.a = $digest"
  } > "$out_dir/pack.toml"

  # The same digest in the `sha256sum -c` shape, so an installer or a person can
  # verify a pack without parsing the manifest.
  printf '%s  %s\n' "$digest" libkode_rt.a > "$out_dir/sha256.archives"

  echo "$name pack: $out_dir ($(wc -c < "$out_dir/libkode_rt.a" | tr -d ' ') bytes, status $status)"
  [ "$status" = verified ] || echo "tools/packs: WARNING $name is marked unverified and will not install" >&2
  built="$built $name"
done

echo "packs built in $out:$built"
