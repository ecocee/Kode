#!/bin/sh
# One-command macOS/Linux setup for Kode.
#
#   curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/setup.sh | sh
#
# Installs the compiler and the two programs a build needs: clang 15 or newer
# (the backend that turns Kode's IR into an object) and a C linker driver
# (`cc`, from the Xcode Command Line Tools on macOS or gcc/clang on Linux).
# It finishes with `kode doctor`, which compiles a three-line program.
#
# Options:
#   --version <tag>    install a specific Kode release
#   --skip-toolchain   install only Kode; do not install clang or gcc
#   -h, --help         this message
#
# macOS gets clang and the linker from the Xcode Command Line Tools;
# `xcode-select --install` opens Apple's installer, so click Install when it
# appears. Linux uses apt-get, dnf, pacman, zypper or apk, which asks for sudo.
#
# KODE_INSTALL_DIR and KODE_BIN_DIR are passed through to install.sh.
set -eu

REPO="${KODE_REPO:-ecocee/Kode}"
VERSION=
SKIP_TOOLCHAIN=
HERE=$(CDPATH= cd -- "$(dirname "$0")" 2>/dev/null && pwd || pwd)

say() { printf '%s\n' "$*"; }
warn() { printf 'kode: %s\n' "$*" >&2; }
die() { printf 'kode: %s\n' "$*" >&2; exit 1; }

usage() {
    cat <<'EOF'
One-command setup for Kode on macOS and Linux.

  sh setup.sh                  install Kode, clang and a C linker
  sh setup.sh --version <version>  install a specific release
  sh setup.sh --skip-toolchain install only Kode
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --version) [ -n "${2:-}" ] || die "--version needs a value"; VERSION=$2; shift 2 ;;
        --version=*) VERSION=${1#--version=}; shift ;;
        --skip-toolchain) SKIP_TOOLCHAIN=yes; shift ;;
        -h|--help) usage; exit 0 ;;
        *) die "unknown argument \`$1'; run with --help" ;;
    esac
done

have() { command -v "$1" >/dev/null 2>&1; }

is_musl() {
    if ldd --version 2>&1 | grep -qi musl; then return 0; fi
    ls /lib/ld-musl-* >/dev/null 2>&1 || return 1
    if ls /lib64/ld-linux-* /lib/ld-linux-* >/dev/null 2>&1; then return 1; fi
    return 0
}

# sudo, or nothing when already root.
as_root() {
    if [ "$(id -u)" = 0 ]; then "$@"; return; fi
    if have sudo; then sudo "$@"; return; fi
    die "need root for \`$*' and sudo is not installed; run it yourself and re-run this script"
}

install_linux_toolchain() {
    if have clang && have cc; then return 0; fi
    if is_musl; then
        die "this is a musl system (for example Alpine) and the published Linux build is glibc-only; build from source or use a glibc distribution"
    fi
    if have apt-get; then
        say 'Installing clang and gcc with apt-get...'
        as_root apt-get update
        as_root apt-get install -y clang build-essential
    elif have dnf; then
        say 'Installing clang and gcc with dnf...'
        as_root dnf install -y clang gcc
    elif have pacman; then
        say 'Installing clang and gcc with pacman...'
        as_root pacman -S --needed --noconfirm clang gcc
    elif have zypper; then
        say 'Installing clang and gcc with zypper...'
        as_root zypper install -y clang gcc
    elif have apk; then
        say 'Installing clang and gcc with apk...'
        as_root apk add clang gcc
    else
        warn 'no supported package manager found; install clang 15+ and gcc yourself'
        return 1
    fi
}

ensure_toolchain() {
    case "$(uname -s 2>/dev/null || true)" in
        Darwin)
            if have clang && have cc; then return 0; fi
            say 'Installing the Xcode Command Line Tools (clang and the linker)...'
            xcode-select --install 2>/dev/null || true
            say 'Apple is opening its installer; click Install, then wait for it to finish.'
            waited=0
            while [ "$waited" -lt 120 ]; do
                if xcode-select -p >/dev/null 2>&1 && have clang && have cc; then
                    return 0
                fi
                sleep 5
                waited=$((waited + 1))
            done
            warn 'the Command Line Tools are not ready yet; finish the installer and run `kode doctor`'
            return 1
            ;;
        Linux)
            install_linux_toolchain
            ;;
        *)
            warn 'unsupported operating system; on Windows use setup.ps1'
            return 1
            ;;
    esac
}

# ---- 1. toolchain ---------------------------------------------------------

if [ -n "$SKIP_TOOLCHAIN" ]; then
    say 'Skipping clang and the C linker (--skip-toolchain).'
else
    if ensure_toolchain; then
        say "  clang      $(clang --version 2>/dev/null | head -n 1)"
        say "  cc         $(cc --version 2>/dev/null | head -n 1 || true)"
    else
        warn 'continuing without a verified toolchain; `kode doctor` will say what is missing'
    fi
fi

# ---- 2. kode --------------------------------------------------------------

if have kode; then
    say "Kode is already installed: $(kode --version 2>/dev/null | head -n 1)"
else
    installer="$HERE/install.sh"
    if [ ! -f "$installer" ]; then
        tmp=$(mktemp "${TMPDIR:-/tmp}/kode-install.XXXXXX") || die 'cannot create a temporary file'
        trap 'rm -f "$tmp"' 0 1 2 15
        url="https://raw.githubusercontent.com/$REPO/main/install.sh"
        if have curl; then
            curl -fsSL "$url" -o "$tmp"
        elif have wget; then
            wget -qO "$tmp" "$url"
        else
            die "need curl or wget to download $url"
        fi
        installer=$tmp
    fi
    set -- --prefix "${KODE_INSTALL_DIR:-${XDG_DATA_HOME:-${HOME:-}/.local/share}/kode}" \
           --bin-dir "${KODE_BIN_DIR:-${HOME:-}/.local/bin}"
    if [ -n "$VERSION" ]; then
        set -- "$@" --version "$VERSION"
    fi
    say 'Installing Kode...'
    # install.sh is POSIX sh, so `sh` runs it the same from a file or a pipe.
    sh "$installer" "$@"
fi

# ---- 3. prove it ----------------------------------------------------------

if ! have kode; then
    maybe="${KODE_BIN_DIR:-${HOME:-}/.local/bin}/kode"
    if [ -f "$maybe" ]; then
        PATH="$(dirname "$maybe"):$PATH"
        export PATH
    fi
fi
have kode || die 'the compiler was installed but `kode` is not on PATH; open a new terminal'

say ''
say 'Checking the toolchain (this compiles a three-line program)...'
if kode doctor; then
    say ''
    say 'Done. Try:'
    say '  kode --version'
    say '  kode run hello.kode'
else
    warn 'Kode is installed but the toolchain is not ready yet; `kode doctor` names the missing piece'
    exit 1
fi
