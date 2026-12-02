#!/bin/sh
# Install the Kode compiler from GitHub Releases.
#
#   curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- --version 0.3.6
#   curl -fsSL .../install.sh | sh -s -- --update
#
# The script downloads one release archive for this machine, verifies it
# against the release's SHA256SUMS.txt, installs it under
# ~/.local/share/kode/versions/<tag>, and links ~/.local/bin/kode at it.
# It installs nothing else: the compiler embeds the runtime archive it links.
#
# Environment overrides (all optional):
#   KODE_VERSION       version to install, same as --version
#   KODE_INSTALL_DIR   installation root        (default ~/.local/share/kode)
#   KODE_BIN_DIR       where the `kode` link goes (default ~/.local/bin)
#   KODE_REPO          owner/name on GitHub     (default ecocee/Kode)
#   KODE_RELEASES_URL  download base URL, for a mirror or a test server
#
# Exit status: 0 on success, 1 on any failure. Nothing is installed until the
# archive has been verified.

set -eu

REPO="${KODE_REPO:-ecocee/Kode}"
DOWNLOAD_BASE="${KODE_RELEASES_URL:-https://github.com/${REPO}/releases/download}"
API_BASE="${KODE_API_URL:-https://api.github.com/repos/${REPO}/releases}"
DATA_HOME="${XDG_DATA_HOME:-${HOME:-}/.local/share}"
INSTALL_ROOT="${KODE_INSTALL_DIR:-${DATA_HOME}/kode}"
BIN_DIR="${KODE_BIN_DIR:-${HOME:-}/.local/bin}"

MARK_BEGIN="# >>> kode installer >>>"
MARK_END="# <<< kode installer <<<"

ACTION=install
VERSION="${KODE_VERSION:-}"

if [ -z "${HOME:-}" ] && [ -z "${KODE_INSTALL_DIR:-}" ]; then
    printf 'kode: HOME is not set; set KODE_INSTALL_DIR and KODE_BIN_DIR explicitly\n' >&2
    exit 1
fi

say() { printf '%s\n' "$*"; }
warn() { printf 'kode: %s\n' "$*" >&2; }
die() {
    printf 'kode: %s\n' "$*" >&2
    exit 1
}

usage() {
    cat <<'EOF'
Install Kode from GitHub Releases.

  sh install.sh                  install the latest stable release
  sh install.sh --version 0.3.6  install a specific version
  sh install.sh --update         install the latest release over this one
  sh install.sh --uninstall      remove the installed compiler and PATH entry

Options:
  --version <version>   a release tag, with or without the leading `v`
  --prefix <dir>        installation root (default ~/.local/share/kode)
  --bin-dir <dir>       where the `kode` link is written (default ~/.local/bin)
  --print-platform      print the detected release platform and exit
  -h, --help            this message

The archive is verified against the release's SHA256SUMS.txt before anything
is installed. Supported release platforms: macos-arm64, linux-x86_64 (glibc),
windows-x86_64. Other platforms build from source; see docs/install.md.
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --version)
            [ $# -ge 2 ] || die "--version needs a value"
            VERSION="$2"
            shift 2
            ;;
        --version=*)
            VERSION="${1#--version=}"
            shift
            ;;
        --update | -u)
            ACTION=update
            shift
            ;;
        --uninstall)
            ACTION=uninstall
            shift
            ;;
        --prefix)
            [ $# -ge 2 ] || die "--prefix needs a directory"
            INSTALL_ROOT="$2"
            shift 2
            ;;
        --bin-dir)
            [ $# -ge 2 ] || die "--bin-dir needs a directory"
            BIN_DIR="$2"
            shift 2
            ;;
        --print-platform)
            ACTION=print-platform
            shift
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            die "unknown argument \`$1'; run with --help"
            ;;
    esac
done

# ---- platform ------------------------------------------------------------

# True on a musl system (Alpine and friends) and false on glibc, including a
# glibc system that happens to have musl installed beside it.
is_musl() {
    if ldd --version 2>&1 | grep -qi musl; then
        return 0
    fi
    ls /lib/ld-musl-* >/dev/null 2>&1 || return 1
    if ls /lib64/ld-linux-* /lib/ld-linux-* >/dev/null 2>&1; then
        return 1
    fi
    return 0
}

# Sets ASSET_OS and ASSET_ARCH, or explains why this machine is unsupported.
detect_platform() {
    machine=$(uname -m 2>/dev/null || true)
    case "$machine" in
        x86_64 | amd64) arch=x86_64 ;;
        arm64 | aarch64) arch=arm64 ;;
        *) die "unsupported CPU architecture \`${machine:-unknown}'. Prebuilt releases exist for x86_64 and arm64; build from source: https://github.com/${REPO}#install" ;;
    esac

    system=$(uname -s 2>/dev/null || true)
    case "$system" in
        Darwin) ASSET_OS=macos ;;
        Linux)
            ASSET_OS=linux
            # Released Linux binaries are built on Ubuntu (glibc). A musl
            # system such as Alpine cannot run them, and downloading one would
            # only produce a confusing "not found" when the loader is missing.
            if is_musl; then
                die "this is a musl system (for example Alpine) and the published Linux build is linked against glibc. Build from source: https://github.com/${REPO}#install"
            fi
            ;;
        MINGW* | MSYS* | CYGWIN*) ASSET_OS=windows ;;
        *) die "unsupported operating system \`${system:-unknown}'. Prebuilt releases exist for macOS, Linux and Windows; on Windows use install.ps1" ;;
    esac

    # The release names architectures per OS: macOS uses arm64, Linux uses
    # aarch64, and both use x86_64. One spelling for both would miss every
    # Linux arm64 archive.
    case "$ASSET_OS" in
        linux) [ "$arch" = arm64 ] && ASSET_ARCH=aarch64 || ASSET_ARCH=x86_64 ;;
        *) ASSET_ARCH=$arch ;;
    esac

    if [ "$ASSET_OS" = windows ] && [ "$ASSET_ARCH" != x86_64 ]; then
        die "there is no prebuilt Windows ${ASSET_ARCH} release; only windows-x86_64 is published"
    fi
}

detect_platform
PLATFORM="${ASSET_OS}-${ASSET_ARCH}"

if [ "$ACTION" = print-platform ]; then
    say "$PLATFORM"
    exit 0
fi

# ---- helpers -------------------------------------------------------------

need() {
    command -v "$1" >/dev/null 2>&1 || die "this installer needs \`$1' on PATH"
}

sha256_of() {
    if command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    elif command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        die "this installer needs \`shasum' or \`sha256sum' to verify the download"
    fi
}

temp_dir=$(mktemp -d 2>/dev/null || mktemp -d -t kode-install)
cleanup() { rm -rf "$temp_dir"; }
trap cleanup EXIT HUP INT TERM

# Download $1 to $2, or exit with a message that separates "this file is not
# published" (HTTP 404) from "the network failed", because those need
# different fixes.
download_or_die() {
    url=$1
    dest=$2
    what=$3
    hint=$4
    if ! curl -fsSL --retry 3 --retry-delay 2 --connect-timeout 15 -o "$dest" "$url"; then
        # curl's exit code alone cannot tell a 404 from a dropped connection
        # (GitHub answers a missing asset with 56 under -f), so ask for the
        # status separately. It is one extra request, only on failure.
        status=$(curl -sSL -I -o /dev/null -w '%{http_code}' --max-time 15 "$url" 2>/dev/null || true)
        case "$status" in
            404 | 410 | 403)
                die "${what} is not published: ${url}
${hint}"
                ;;
            000 | "")
                die "cannot reach GitHub to download ${what}: ${url}
Check your network connection and try again."
                ;;
            *)
                die "download failed for ${what} (HTTP ${status}): ${url}
${hint}"
                ;;
        esac
    fi
}

# The newest published tag, from the API; if the API is rate limited or
# unreachable, follow the /releases/latest redirect instead.
latest_tag() {
    tag=$(curl -fsSL --max-time 20 -H 'Accept: application/vnd.github+json' \
        "$API_BASE/latest" 2>/dev/null |
        sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' |
        head -n 1) || tag=
    if [ -n "$tag" ]; then
        printf '%s\n' "$tag"
        return 0
    fi
    final=$(curl -fsSIL --max-time 20 -o /dev/null -w '%{url_effective}' \
        "https://github.com/${REPO}/releases/latest" 2>/dev/null) ||
        die "cannot reach GitHub to find the latest release; pass --version <tag> or check your network"
    tag=${final##*/}
    case "$tag" in
        "" | */* | latest) die "cannot find the latest release; pass --version <tag>" ;;
    esac
    printf '%s\n' "$tag"
}

# Accepts `0.3.6`, `v0.3.6` and tags with a suffix.
normalize_tag() {
    tag=$1
    tag=${tag#v}
    case "$tag" in
        "" | *[!A-Za-z0-9._-]*)
            die "\`$1' is not a valid release version"
            ;;
    esac
    printf 'v%s\n' "$tag"
}

# The checksum recorded for $1 in the manifest $2.
expected_sha() {
    want=$(awk -v f="$1" '{ n = $2; sub(/^\*/, "", n); if (n == f) { print $1; exit } }' "$2")
    case "$want" in
        "") die "SHA256SUMS.txt does not list $1; this release is incomplete" ;;
        *[!0-9a-f]*) die "SHA256SUMS.txt has a malformed checksum for $1" ;;
    esac
    [ ${#want} -eq 64 ] || die "SHA256SUMS.txt has a malformed checksum for $1"
    printf '%s\n' "$want"
}

# ---- PATH ----------------------------------------------------------------

# The login shell decides which file a new terminal reads. Only files that
# already exist are touched, and the block is idempotent.
profile_candidates() {
    shell_name=${SHELL##*/}
    case "$shell_name" in
        zsh) printf '%s\n' "${HOME}/.zshrc" ;;
        fish)
            [ -d "${HOME}/.config/fish" ] && printf '%s\n' "${HOME}/.config/fish/config.fish"
            ;;
        bash)
            if [ "$(uname -s 2>/dev/null)" = Darwin ]; then
                printf '%s\n' "${HOME}/.bash_profile"
            else
                printf '%s\n' "${HOME}/.bashrc"
            fi
            ;;
        *)
            printf '%s\n' "${HOME}/.profile"
            ;;
    esac
}

add_to_path() {
    case ":${PATH}:" in
        *":${BIN_DIR}:"*) say "  ${BIN_DIR} is already on PATH"; return 0 ;;
    esac

    added=
    for profile in $(profile_candidates); do
        if grep -qF "$MARK_BEGIN" "$profile" 2>/dev/null; then
            say "  PATH entry already in ${profile}"
            added=yes
            continue
        fi
        {
            printf '\n%s\n' "$MARK_BEGIN"
            case "$profile" in
                */config.fish) printf 'set -gx PATH "%s" $PATH\n' "$BIN_DIR" ;;
                *) printf 'export PATH="%s:$PATH"\n' "$BIN_DIR" ;;
            esac
            printf '%s\n' "$MARK_END"
        } >>"$profile"
        say "  added ${BIN_DIR} to PATH in ${profile}"
        added=yes
    done

    if [ -z "$added" ]; then
        say "  add this to your shell profile: export PATH=\"${BIN_DIR}:\$PATH\""
    else
        say "  open a new terminal, or run: . $(profile_candidates | head -n 1)"
    fi
}

remove_from_path() {
    for profile in $(profile_candidates) "${HOME}/.profile" "${HOME}/.bashrc" "${HOME}/.bash_profile" "${HOME}/.zshrc"; do
        [ -f "$profile" ] || continue
        grep -qF "$MARK_BEGIN" "$profile" 2>/dev/null || continue
        tmp="${profile}.kode.$$"
        awk -v b="$MARK_BEGIN" -v e="$MARK_END" '
            $0 == b { skip = 1; next }
            $0 == e { skip = 0; next }
            !skip { print }
        ' "$profile" >"$tmp" && mv "$tmp" "$profile"
        say "  removed the PATH entry from ${profile}"
    done
}

# ---- actions -------------------------------------------------------------

uninstall() {
    case "$INSTALL_ROOT" in
        "" | / | "${HOME:-/nonexistent}" | "$HOME") die "refusing to remove \`${INSTALL_ROOT}': not an installation directory" ;;
    esac
    if [ -L "${BIN_DIR}/kode" ] || [ -e "${BIN_DIR}/kode" ]; then
        rm -f "${BIN_DIR}/kode"
        say "removed ${BIN_DIR}/kode"
    fi
    if [ -d "$INSTALL_ROOT" ]; then
        rm -rf "$INSTALL_ROOT"
        say "removed ${INSTALL_ROOT}"
    else
        say "nothing installed at ${INSTALL_ROOT}"
    fi
    remove_from_path
    say "Kode uninstalled."
}

install() {
    need curl
    need tar
    need uname

    # `latest` is a common value for a version variable; treat it as "resolve
    # the latest release" whether it came from --version or KODE_VERSION.
    case "$VERSION" in latest | LATEST | stable) VERSION= ;; esac

    if [ -z "$VERSION" ]; then
        say "Finding the latest Kode release..."
        tag=$(latest_tag)
    else
        tag=$(normalize_tag "$VERSION")
    fi
    version=${tag#v}
    asset="kode-${tag}-${PLATFORM}.tar.gz"
    release_url="https://github.com/${REPO}/releases/tag/${tag}"

    previous=
    [ -f "${INSTALL_ROOT}/current" ] && previous=$(cat "${INSTALL_ROOT}/current" 2>/dev/null || true)

    say "Installing Kode ${version} (${PLATFORM})"

    manifest="${temp_dir}/SHA256SUMS.txt"
    archive="${temp_dir}/${asset}"
    download_or_die "${DOWNLOAD_BASE}/${tag}/SHA256SUMS.txt" "$manifest" \
        "the checksum manifest for ${tag}" \
        "Published releases: ${release_url}"
    download_or_die "${DOWNLOAD_BASE}/${tag}/${asset}" "$archive" \
        "the ${PLATFORM} archive for ${tag}" \
        "This platform may not be built for that release. Files are listed at ${release_url};\nbuild from source with: cargo build --release -p kode-cli"

    want=$(expected_sha "$asset" "$manifest")
    got=$(sha256_of "$archive")
    if [ "$want" != "$got" ]; then
        die "checksum mismatch for ${asset}
  expected ${want}
  got      ${got}
The download is corrupt or has been tampered with; nothing was installed."
    fi
    say "  checksum ok (sha256 ${want})"

    unpack="${temp_dir}/unpack"
    mkdir -p "$unpack"
    tar -xzf "$archive" -C "$unpack" || die "cannot extract ${asset}"

    exe=kode
    [ "$ASSET_OS" = windows ] && exe=kode.exe
    binary="${unpack}/${exe}"
    [ -f "$binary" ] || die "${asset} does not contain ${exe}; nothing was installed"
    chmod 755 "$binary" 2>/dev/null || true

    # A binary for the wrong architecture, or one linked against a newer libc,
    # fails here rather than on the user's first build.
    reported=$("$binary" --version 2>/dev/null | head -n 1) || reported=
    case "$reported" in
        "kode ${version}"*) ;;
        *)
            die "the downloaded compiler did not run correctly (it reported \`${reported:-nothing}'). Nothing was installed; build from source: https://github.com/${REPO}#install"
            ;;
    esac

    mkdir -p "${INSTALL_ROOT}/versions" "$BIN_DIR"
    dest="${INSTALL_ROOT}/versions/${tag}"
    staged="${dest}.new.$$"
    rm -rf "$staged"
    mkdir -p "$staged"
    # The archive's contents are kode, README.md, CHANGELOG.md and LICENSE.
    cp -R "${unpack}/." "${staged}/" || die "cannot move the extracted files into ${staged}"
    rm -rf "$dest"
    mv "$staged" "$dest"
    printf '%s\n' "$tag" >"${INSTALL_ROOT}/current"

    link="${BIN_DIR}/kode"
    if ! ln -sfn "${dest}/${exe}" "$link" 2>/dev/null; then
        # Filesystems without symlinks (some Windows shells) get a copy.
        cp "${dest}/${exe}" "$link" || die "cannot write ${link}"
    fi
    say "  installed ${dest}/kode"

    add_to_path

    # Installing the compiler and being able to compile are two different
    # things: the released binary still asks the machine for clang and a C
    # linker. Say so once, without failing an install that worked.
    if ! "${dest}/${exe}" doctor >/dev/null 2>&1; then
        warn "Kode is installed, but this machine is not ready to compile programs."
        warn "Run \`kode doctor\` to see the missing piece; \`kode run\` needs clang 15+ and a C linker."
    fi

    say ""
    say "Kode ${version} is installed."
    if [ -n "$previous" ] && [ "$previous" != "$tag" ]; then
        say "  replaced ${previous}"
    fi
    say "  kode --version"
    say "  kode run hello.kode"
}

case "$ACTION" in
    install | update) install ;;
    uninstall) uninstall ;;
esac
