#!/bin/sh
# Install the Kode compiler from GitHub Releases.
#
#   curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/install.sh | sh
#   curl -fsSL .../install.sh | sh -s -- --version <version>
#   curl -fsSL .../install.sh | sh -s -- --update
#   sh install.sh --from ./kode-v<version>-macos-arm64.tar.gz   # offline
#   sh install.sh --dry-run                                 # show, change nothing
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
FROM=
SUMS=
DRY_RUN=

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
  sh install.sh --version <version>  install a specific version
  sh install.sh --update         install the latest release over this one
  sh install.sh --uninstall      remove the installed compiler and PATH entry
  sh install.sh --from <archive> install a release archive already on disk
  sh install.sh --dry-run        print what would change and exit

Options:
  --version <version>   a release tag, with or without the leading `v`
  --from <archive>      install this .tar.gz instead of downloading one
  --sums <file>         SHA256SUMS.txt for --from (default: beside the archive)
  --prefix <dir>        installation root (default ~/.local/share/kode)
  --bin-dir <dir>       where the `kode` link is written (default ~/.local/bin)
  --dry-run             show the plan, change nothing
  --print-platform      print the detected release platform and exit
  -h, --help            this message

With --from nothing is downloaded: the archive keeps its release file name, so
the version and platform are read from it, and it is verified against the
SHA256SUMS.txt beside it (or --sums <file>). Otherwise the archive is verified
against the release's SHA256SUMS.txt before anything is installed.

Supported release platforms: macos-arm64, linux-x86_64 (glibc),
windows-x86_64. Other platforms build from source; see docs/guides/install.md.
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --version)
            [ -n "${2:-}" ] || die "--version needs a value"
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
            [ -n "${2:-}" ] || die "--prefix needs a directory"
            INSTALL_ROOT="$2"
            shift 2
            ;;
        --bin-dir)
            [ -n "${2:-}" ] || die "--bin-dir needs a directory"
            BIN_DIR="$2"
            shift 2
            ;;
        --from)
            [ -n "${2:-}" ] || die "--from needs an archive path"
            FROM="$2"
            shift 2
            ;;
        --from=*)
            FROM="${1#--from=}"
            [ -n "$FROM" ] || die "--from needs an archive path"
            shift
            ;;
        --sums)
            [ -n "${2:-}" ] || die "--sums needs a file path"
            SUMS="$2"
            shift 2
            ;;
        --sums=*)
            SUMS="${1#--sums=}"
            [ -n "$SUMS" ] || die "--sums needs a file path"
            shift
            ;;
        --dry-run | -n)
            DRY_RUN=yes
            shift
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

if [ -n "$SUMS" ] && [ -z "$FROM" ]; then
    die "--sums only means something with --from"
fi
if [ -n "$FROM" ]; then
    case "$ACTION" in
        uninstall) die "--from cannot be combined with --uninstall" ;;
        print-platform) die "--from cannot be combined with --print-platform" ;;
    esac
fi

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

# Accepts `0.3.6`, `v0.3.6` and tags with a suffix (any valid release tag).
normalize_tag() {
    tag=$1
    tag=${tag#v}
    case "$tag" in
        "" | [!A-Za-z0-9]* | *[!A-Za-z0-9._-]*)
            die "\`$1' is not a valid release version"
            ;;
    esac
    printf 'v%s\n' "$tag"
}

# The checksum recorded for $1 in the manifest $2.
expected_sha() {
    want=$(awk -v f="$1" '{
        name = $2; sub(/\r$/, "", name); sub(/^\*/, "", name)
        if (name == f) { hash = $1; sub(/\r$/, "", hash); print hash; exit }
    }' "$2")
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

    # Candidates go through a file: a HOME with a space must not turn one
    # profile path into two words.
    candidates="${temp_dir}/profiles"
    profile_candidates >"$candidates"

    added=
    while IFS= read -r profile; do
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
    done <"$candidates"

    if [ -z "$added" ]; then
        say "  add this to your shell profile: export PATH=\"${BIN_DIR}:\$PATH\""
    else
        say "  open a new terminal, or run: . $(head -n 1 "$candidates")"
    fi
}

# Every profile that carries the installer's block, whether or not it is the
# login shell's profile today.
profiles_with_mark() {
    candidates="${temp_dir}/profiles-all"
    {
        profile_candidates
        printf '%s\n' "${HOME:-}/.profile" "${HOME:-}/.bashrc" "${HOME:-}/.bash_profile" "${HOME:-}/.zshrc"
    } >"$candidates"
    while IFS= read -r profile; do
        [ -f "$profile" ] || continue
        grep -qF "$MARK_BEGIN" "$profile" 2>/dev/null || continue
        printf '%s\n' "$profile"
    done <"$candidates" | awk '!seen[$0]++'
}

# What add_to_path would do, without doing it.
plan_path() {
    case ":${PATH}:" in
        *":${BIN_DIR}:"*)
            say "  PATH       ${BIN_DIR} is already on PATH"
            return 0
            ;;
    esac
    candidates="${temp_dir}/profiles"
    profile_candidates >"$candidates"
    planned=
    while IFS= read -r profile; do
        if grep -qF "$MARK_BEGIN" "$profile" 2>/dev/null; then
            say "  PATH       entry already in ${profile}"
        else
            say "  PATH       would add ${BIN_DIR} to ${profile}"
        fi
        planned=yes
    done <"$candidates"
    if [ -z "$planned" ]; then
        say "  PATH       no shell profile found; would print the export line"
    fi
    return 0
}

remove_from_path() {
    marked="${temp_dir}/profiles-marked"
    profiles_with_mark >"$marked"
    while IFS= read -r profile; do
        tmp="${profile}.kode.$$"
        awk -v b="$MARK_BEGIN" -v e="$MARK_END" '
            $0 == b { skip = 1; next }
            $0 == e { skip = 0; next }
            !skip { print }
        ' "$profile" >"$tmp" && mv "$tmp" "$profile"
        say "  removed the PATH entry from ${profile}"
    done <"$marked"
}

# ---- actions -------------------------------------------------------------

uninstall() {
    root=$(printf '%s\n' "$INSTALL_ROOT" | sed 's:/*$::')
    case "$root" in
        "" | / | "${HOME:-/nonexistent}") die "refusing to remove \`${INSTALL_ROOT}': not an installation directory" ;;
    esac
    # /home, /usr and the like belong to the system; an installation root has a
    # parent of its own.
    if [ "$(dirname "$root")" = / ]; then
        die "refusing to remove \`${INSTALL_ROOT}': not an installation directory"
    fi

    if [ -n "$DRY_RUN" ]; then
        say "Dry run: nothing was changed."
        if [ -L "${BIN_DIR}/kode" ] || [ -e "${BIN_DIR}/kode" ]; then
            say "  would remove ${BIN_DIR}/kode"
        else
            say "  nothing at ${BIN_DIR}/kode"
        fi
        if [ -d "$root" ]; then
            say "  would remove ${root}"
        else
            say "  nothing installed at ${root}"
        fi
        marked="${temp_dir}/profiles-marked"
        profiles_with_mark >"$marked"
        if [ -s "$marked" ]; then
            while IFS= read -r profile; do
                say "  would remove the PATH entry from ${profile}"
            done <"$marked"
        else
            say "  no PATH entry to remove"
        fi
        return 0
    fi

    if [ -L "${BIN_DIR}/kode" ] || [ -e "${BIN_DIR}/kode" ]; then
        rm -f "${BIN_DIR}/kode"
        say "removed ${BIN_DIR}/kode"
    fi
    if [ -d "$root" ]; then
        rm -rf "$root"
        say "removed ${root}"
    else
        say "nothing installed at ${root}"
    fi
    remove_from_path
    say "Kode uninstalled."
}

# Reads the tag (and, when the file name carries it, the platform) out of an
# archive named the way releases are, and refuses one built for another machine.
local_archive() {
    file=$1
    stem=${file##*/}
    stem=${stem%.tar.gz}
    rest=${stem#kode-v}

    file_platform=
    file_version=
    if [ "$rest" != "$stem" ]; then
        file_version=$rest
        for candidate in macos-arm64 macos-x86_64 linux-x86_64 linux-aarch64 windows-x86_64; do
            case "$rest" in
                *-"$candidate")
                    file_platform=$candidate
                    file_version=${rest%-"$candidate"}
                    ;;
            esac
        done
    fi

    # A linux-x86_64 archive on a Mac would extract and then fail to run; that
    # is better said here, before anything is unpacked.
    if [ -n "$file_platform" ] && [ "$file_platform" != "$PLATFORM" ]; then
        die "\`${stem}.tar.gz' is built for ${file_platform}, but this machine is ${PLATFORM}"
    fi

    tag=
    if [ -n "$file_version" ]; then
        tag=$(normalize_tag "$file_version")
    fi

    if [ -n "$VERSION" ]; then
        wanted_tag=$(normalize_tag "$VERSION")
        if [ -n "$tag" ] && [ "$tag" != "$wanted_tag" ]; then
            die "\`${stem}.tar.gz' is the ${tag} archive, but --version asked for ${wanted_tag}"
        fi
        tag=$wanted_tag
    fi

    if [ -z "$tag" ]; then
        die "cannot read a release version from \`${stem}.tar.gz'
Releases are named kode-v<version>-<platform>.tar.gz; pass --version <tag> for a renamed file."
    fi

    # The manifest names the release's own file, so a renamed archive is still
    # looked up under the name the release gave it rather than the local one.
    asset="kode-${tag}-${PLATFORM}.tar.gz"
}

install() {
    need tar
    need uname

    # `latest` is a common value for a version variable; treat it as "resolve
    # the latest release" whether it came from --version or KODE_VERSION.
    case "$VERSION" in latest | LATEST | stable) VERSION= ;; esac

    previous=
    [ -f "${INSTALL_ROOT}/current" ] && previous=$(cat "${INSTALL_ROOT}/current" 2>/dev/null || true)

    manifest=
    archive=

    if [ -n "$FROM" ]; then
        # Offline: the archive and its manifest are already on this machine and
        # nothing in this branch goes near the network.
        [ -f "$FROM" ] || die "no archive at ${FROM}"
        archive=$FROM
        asset=${archive##*/}
        local_archive "$archive"
        origin="archive ${archive}"
        if [ -n "$SUMS" ]; then
            manifest=$SUMS
        else
            manifest=$(dirname "$archive")/SHA256SUMS.txt
        fi
        if [ ! -f "$manifest" ]; then
            die "no checksum manifest at ${manifest}
Put the release's SHA256SUMS.txt beside the archive, or pass --sums <file>."
        fi
    else
        # A dry run with a version in hand resolves everything locally; only a
        # real download, or asking for `latest`, needs curl.
        if [ -z "$DRY_RUN" ] || [ -z "$VERSION" ]; then
            need curl
        fi
        if [ -z "$VERSION" ]; then
            say "Finding the latest Kode release..."
            tag=$(latest_tag)
        else
            tag=$(normalize_tag "$VERSION")
        fi
        version=${tag#v}
        asset="kode-${tag}-${PLATFORM}.tar.gz"
        release_url="https://github.com/${REPO}/releases/tag/${tag}"
        origin="${DOWNLOAD_BASE}/${tag}/${asset}"
        # A dry run reports the download instead of spending it.
        if [ -z "$DRY_RUN" ]; then
            manifest="${temp_dir}/SHA256SUMS.txt"
            archive="${temp_dir}/${asset}"
            download_or_die "${DOWNLOAD_BASE}/${tag}/SHA256SUMS.txt" "$manifest" \
                "the checksum manifest for ${tag}" \
                "Published releases: ${release_url}"
            download_or_die "${DOWNLOAD_BASE}/${tag}/${asset}" "$archive" \
                "the ${PLATFORM} archive for ${tag}" \
                "This platform may not be built for that release. Files are listed at ${release_url};\nbuild from source with: cargo build --release -p kode-cli"
        fi
    fi

    version=${tag#v}
    exe=kode
    [ "$ASSET_OS" = windows ] && exe=kode.exe

    if [ -n "$DRY_RUN" ]; then
        say "Dry run for Kode ${version} (${PLATFORM})"
    else
        say "Installing Kode ${version} (${PLATFORM})"
    fi

    if [ -n "$archive" ]; then
        want=$(expected_sha "$asset" "$manifest")
        got=$(sha256_of "$archive")
        if [ "$want" != "$got" ]; then
            die "checksum mismatch for ${asset}
  expected ${want}
  got      ${got}
The archive is corrupt or has been tampered with; nothing was installed."
        fi
        say "  checksum ok (sha256 ${want})"
    fi

    dest="${INSTALL_ROOT}/versions/${tag}"
    link="${BIN_DIR}/kode"

    if [ -n "$DRY_RUN" ]; then
        say "  source     ${origin}"
        if [ -n "$archive" ]; then
            say "  manifest   ${manifest}"
        else
            say "  manifest   ${DOWNLOAD_BASE}/${tag}/SHA256SUMS.txt (would be downloaded and verified)"
        fi
        say "  install    ${dest}"
        if [ -L "$link" ] || [ -e "$link" ]; then
            say "  link       ${link} would point at ${dest}/${exe} (replacing the current link)"
        else
            say "  link       ${link} -> ${dest}/${exe}"
        fi
        plan_path
        if [ -n "$previous" ] && [ "$previous" != "$tag" ]; then
            say "  current    ${previous} -> ${tag}"
        else
            say "  current    ${tag}"
        fi
        say ""
        say "Dry run: nothing was changed."
        return 0
    fi

    unpack="${temp_dir}/unpack"
    mkdir -p "$unpack"
    tar -xzf "$archive" -C "$unpack" || die "cannot extract ${asset}"

    # Two archive layouts are accepted: the managed SDK (`bin/kode` beside
    # `bin/kode-codegen` and `lib/`) and the older single-binary archive
    # (`kode` at the root). The SDK form is preferred because the compiler then
    # finds its bundled backend instead of asking the machine for clang.
    if [ -f "${unpack}/bin/${exe}" ]; then
        binary="${unpack}/bin/${exe}"
        dest_exe="${dest}/bin/${exe}"
    else
        binary="${unpack}/${exe}"
        dest_exe="${dest}/${exe}"
    fi
    [ -f "$binary" ] || die "${asset} does not contain ${exe} (at the root or under bin/); nothing was installed"
    chmod 755 "$binary" 2>/dev/null || true

    # A binary for the wrong architecture, or one linked against a newer libc,
    # fails here rather than on the user's first build.
    reported=$("$binary" --version 2>/dev/null | head -n 1) || reported=
    case "$reported" in
        "kode ${version}"*) ;;
        *)
            die "the compiler in ${asset} did not run correctly (it reported \`${reported:-nothing}'). Nothing was installed; build from source: https://github.com/${REPO}#install"
            ;;
    esac

    mkdir -p "${INSTALL_ROOT}/versions" "$BIN_DIR"
    staged="${dest}.new.$$"
    rm -rf "$staged"
    mkdir -p "$staged"
    # The archive holds either the SDK (bin/, lib/, VERSION) or the older
    # single binary plus README.md, CHANGELOG.md and LICENSE. Both are copied
    # whole: the bundled tools must stay beside the compiler.
    cp -R "${unpack}/." "${staged}/" || die "cannot move the extracted files into ${staged}"
    rm -rf "$dest"
    mv "$staged" "$dest"
    printf '%s\n' "$tag" >"${INSTALL_ROOT}/current"

    if ! ln -sfn "$dest_exe" "$link" 2>/dev/null; then
        # Filesystems without symlinks (some Windows shells) get a copy.
        cp "$dest_exe" "$link" || die "cannot write ${link}"
    fi
    say "  installed ${dest_exe}"

    add_to_path

    # Installing the compiler and being able to compile are two different
    # things: the released binary still asks the machine for clang and a C
    # linker. Say so once, without failing an install that worked.
    if ! "$dest_exe" doctor >/dev/null 2>&1; then
        warn "Kode is installed, but this machine is not ready to compile programs."
        warn "Run \`kode doctor\` to see the missing piece; the SDK archive bundles a backend, a single-binary archive needs clang 15+ and a C linker."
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
