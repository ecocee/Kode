# Installing Kode

## One line

```bash
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/setup.sh | sh
```

On macOS and Linux that is the whole setup: `setup.sh` installs the compiler,
then clang 15+ and a C linker (the Xcode Command Line Tools on macOS, or
`clang` and `build-essential`/`gcc` through apt-get, dnf, pacman, zypper or apk
on Linux), and runs `kode doctor`. Apple opens its own installer window on
macOS; click Install. Use `install.sh` instead when the toolchain is already
installed and only the compiler is wanted.

```powershell
irm https://raw.githubusercontent.com/ecocee/Kode/main/setup.ps1 | iex
```

On Windows that is the whole setup: `setup.ps1` installs the compiler, then
LLVM (`clang`) and MinGW-w64 (`gcc`) through winget, sets `KODE_CLANG` and
`KODE_CC` to them, and runs `kode doctor`. Windows shows its normal permission
prompt for the machine-wide LLVM package. Use `install.ps1` instead when the
toolchain is already installed and only the compiler is wanted.

The installer downloads one archive from [GitHub
Releases](https://github.com/ecocee/Kode/releases), checks it against the
release's `SHA256SUMS.txt`, and installs the compiler. The installer itself
needs only `curl` and `tar`; the compiler embeds the runtime archive, so there
is no separate runtime to install.

Compiling a program is a separate requirement: the released `kode` asks the
machine for `clang` 15 or newer and a C linker (`cc`). The installer runs
`kode doctor` at the end and warns, without failing, when they are missing. See
[Requirements](../README.md#install).

```bash
kode --version
kode run examples/hello.kode    # from a source checkout
printf 'print("hello")\n' > hello.kode && kode run hello.kode
```

## Where it installs

| | Unix (`install.sh`) | Windows (`install.ps1`) |
|---|---|---|
| Compiler | `~/.local/share/kode/versions/<tag>/kode` | `%LOCALAPPDATA%\Kode\versions\<tag>\kode.exe` |
| Command | `~/.local/bin/kode` (symlink) | `%LOCALAPPDATA%\Kode\bin\kode.exe` (copy) |
| Docs | beside the binary: `README.md`, `CHANGELOG.md`, `LICENSE` | same |

`KODE_INSTALL_DIR` and `KODE_BIN_DIR` override the two directories; the script
flags `--prefix` and `--bin-dir` (`-InstallDir`, `-BinDir`) do the same.
Existing versions stay under `versions/`, so changing version never destroys the
one that was working.

When the release archive is the self-contained SDK, the install directory also
holds `bin/kode-codegen`, the LLD flavour and `lib/libLLVM.*`, and `kode` uses
them instead of asking the machine for clang. To install such an SDK from a
checkout today, build it and install the archive:

```sh
tools/sdk/build.sh /tmp/kode-sdk          # or --jobs 1 on a laptop
tar -czf kode-v0.3.8-macos-arm64.tar.gz -C /tmp/kode-sdk .
(cd /tmp && shasum -a 256 kode-v0.3.8-macos-arm64.tar.gz > SHA256SUMS.txt)
sh install.sh --from /tmp/kode-v0.3.8-macos-arm64.tar.gz --sums /tmp/SHA256SUMS.txt
```

### PATH

If the bin directory is not already on `PATH`, the installer appends one marked
block to the profile your login shell reads:

| Shell | File |
|---|---|
| zsh (the macOS default) | `~/.zshrc` |
| bash on Linux | `~/.bashrc` |
| bash on macOS | `~/.bash_profile` |
| fish | `~/.config/fish/config.fish` (only if the directory exists) |
| anything else | `~/.profile` |

The block is delimited by `# >>> kode installer >>>` and
`# <<< kode installer <<<`, is written once no matter how many times you
install, and is removed by `--uninstall`. A shell that is already open keeps its
old `PATH`; open a new terminal or source the file. Windows writes the user
`Path` variable (not the system one) and updates the current session.

## Versions

```bash
# latest stable release
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/install.sh | sh

# a specific tag, with or without the leading v
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/install.sh | sh -s -- --version 0.3.8

# upgrade whatever is installed to the latest release
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/install.sh | sh -s -- --update
```

```powershell
.\install.ps1 -Version 0.3.8
.\install.ps1 -Update
```

`--update` is the same download and verification as an install; it is named
separately because that is the operation you mean. `KODE_VERSION` sets the same
value as `--version` for scripted installs, and `latest` (also the default) is
accepted in either place.

"Latest" comes from the GitHub API. If the API is rate-limited or blocked, the
installer follows the `/releases/latest` redirect instead; if neither works it
stops and asks for `--version`.

## Uninstall

```bash
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/install.sh | sh -s -- --uninstall
```

```powershell
.\install.ps1 -Uninstall
```

This removes the command, the version directory and the marked PATH block. It
does not touch your programs, packages or shell history. If you installed with a
custom prefix, pass the same `--prefix`/`--bin-dir` so the right files are
removed. Both installers refuse to remove a system location — `/`, `/home`, a
drive root, `%LOCALAPPDATA%` or your home directory — so a mistyped prefix
cannot delete anything but Kode.

## Checksums

Every release carries `SHA256SUMS.txt` listing every asset:

```
ceeb68c8ecc65fb073e314b660a8fee856427b96c4b4cbe93c73a55ce4c9f20b  kode-v0.3.7-linux-x86_64.tar.gz
1722dc77e949c305a22ce4f07412e36246feb7b98d7f83b7e4f370a46e89954c  kode-v0.3.7-macos-arm64.tar.gz
5d591bea8438096329b07f6bd1c9b99bb24e7f095fc3245a665a92e8b8fd58e0 *kode-v0.3.7-windows-x86_64.tar.gz
```

The installer refuses to proceed when the archive is missing from the manifest,
when the recorded digest is malformed, or when the download does not match. It
verifies before extracting anything, and it checks that the extracted compiler
runs and reports the requested version before linking it into `PATH`; a failed
check leaves the previous installation untouched.

To verify by hand:

```bash
curl -fsSLO https://github.com/ecocee/Kode/releases/download/v0.3.7/kode-v0.3.7-macos-arm64.tar.gz
curl -fsSLO https://github.com/ecocee/Kode/releases/download/v0.3.7/SHA256SUMS.txt
grep macos-arm64 SHA256SUMS.txt | shasum -a 256 -c -     # or sha256sum -c -
```

## Offline install

`--from` installs a release archive you already have, without downloading
anything: the machine needs `tar` and `shasum` or `sha256sum`, not `curl`, and
the installer never contacts GitHub.

```bash
# on a machine with network access
curl -fsSLO https://github.com/ecocee/Kode/releases/download/v0.3.7/kode-v0.3.7-macos-arm64.tar.gz
curl -fsSLO https://github.com/ecocee/Kode/releases/download/v0.3.7/SHA256SUMS.txt

# copy both files to the offline machine, then
sh install.sh --from ./kode-v0.3.7-macos-arm64.tar.gz
```

The manifest is read from `SHA256SUMS.txt` beside the archive; `--sums <file>`
points at a copy somewhere else. The archive must keep its release file name,
because the version and platform are read from it, so a renamed file needs
`--version <tag>` as well. An archive built for another platform (a
`linux-x86_64` archive on a Mac, say) is refused before anything is extracted,
and the checksum is checked first too, so a truncated or altered copy installs
nothing.

Nothing else changes: same installation directory, same PATH block, same
`--prefix`, `--bin-dir` and `--uninstall` behaviour. `--from` is the supported
path for an air-gapped machine, and it is also how you install a release that
is no longer downloadable.

## Dry runs

`--dry-run` prints what the installer would do and exits without changing
anything:

```bash
sh install.sh --dry-run                            # latest, from the network
sh install.sh --version 0.3.7 --dry-run
sh install.sh --from ./kode-v0.3.7-macos-arm64.tar.gz --dry-run
sh install.sh --uninstall --dry-run
```

It reports the detected platform, the version and tag, where the archive and
manifest come from, the version directory and link that would be written,
whether the PATH entry is missing, already present or already on `PATH`, and
which version would be replaced.

A local archive's checksum is verified during the dry run, so a corrupt or
tampered file is reported before you commit to installing it; nothing is
extracted or run. An online dry run downloads no archive, and with `--version`
it does not use the network at all. Use it to check a custom `--prefix` or
`--bin-dir` before writing anything.

## Version-pinned installer URLs

The one-liners above always fetch `setup.sh`/`setup.ps1` (and the installer
they call) from `main`, so a fresh install tracks the tip of the default branch.
For a reproducible setup, pin both the script and the release:

```bash
# Unix: a specific installer revision plus a specific release tag
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/<commit>/install.sh | sh -s -- --version 0.3.8
```

```powershell
# Windows
$script = Invoke-RestMethod https://raw.githubusercontent.com/ecocee/Kode/<commit>/install.ps1
& ([scriptblock]::Create($script)) -Version 0.3.8
```

Every release also carries its own copy of both installers as release assets, so
an air-gapped or pinned install can use the installer that shipped with that
release instead of fetching from `main`.

## Channels

`--version` (and `KODE_VERSION`) accept any published tag, including prerelease
ones such as `0.4.0-rc1`. There is no separate "nightly" channel yet; prerelease
tags are the supported way to test an unreleased build. `latest` (the default)
resolves to the newest stable release returned by the GitHub API.

## Shell completions

```bash
kode completions bash  > /etc/bash_completion.d/kode   # or ~/.local/share/bash-completion/completions/kode
kode completions zsh   > ~/.zfunc/_kode
kode completions fish  > ~/.config/fish/completions/kode.fish
kode completions powershell | Out-File -Append $PROFILE
```

## Supported platforms

Release assets follow one pattern: `kode-v<version>-<os>-<arch>.tar.gz`, with
`<arch>` spelled `arm64` on macOS and `aarch64` on Linux (both use `x86_64`).

| Platform | Asset | Published |
|---|---|---|
| macOS arm64 | `kode-v<version>-macos-arm64.tar.gz` | yes |
| Linux x86-64 (glibc) | `kode-v<version>-linux-x86_64.tar.gz` | yes |
| Windows x86-64 | `kode-v<version>-windows-x86_64.tar.gz` (contains `kode.exe`) | yes, preview |
| Debian/Ubuntu x86-64 | `kode-v<version>-linux-x86_64.deb` | yes |
| Linux arm64 | `kode-v<version>-linux-aarch64.tar.gz` | not built; build from source |
| Linux musl (x86-64) | target pack `linux-x86_64-musl` | not a published binary; install the pack with `kode target add` |
| macOS x86-64 | `kode-v<version>-macos-x86_64.tar.gz` | not built; build from source |

The installer maps the machine it is on to one of those asset names. On a
platform with no published asset it stops and names the release page instead of
downloading something that cannot run.

Linux archives are built on Ubuntu 24.04 and need a glibc-based distribution. On
musl (Alpine) the installer refuses with an explanation, because the binary
would fail at the loader.

A release is cut from a tagged commit, so the installer delivers that tree, not
the tip of `main`. When the two differ, `kode --version` still reports the tag;
build from source if you need a change that has not been released yet.

`sh install.sh --print-platform` prints the asset platform the script detected,
which is the fastest way to report a detection bug.

## Distribution channels (evaluation)

- **Homebrew (macOS/Linux):** a tap formula can point at the existing
  `kode-v<version>-macos-arm64.tar.gz` / `linux-x86_64.tar.gz` plus the
  published SHA-256, so no new build is needed. Recommended as the next
  distribution step; not yet published.
- **Scoop (Windows):** a manifest can point at the Windows tarball; the
  binary is not code-signed, so SmartScreen will still prompt. Recommended
  only after signing is in place.
- **Windows code signing / MSI:** requires a code-signing certificate
  (paid) and SmartScreen reputation; not implemented. The current `.tar.gz`
  + `tar.exe` flow stays the supported path.

## Windows notes

`install.ps1` uses `tar.exe`, which is part of Windows 10 1803 and later, so no
extra tool is required. It requires PowerShell 5.1 or newer. The binary is not
code-signed; SmartScreen may ask for confirmation the first time it runs. The
Windows build is produced by CI, and `install.ps1` is now executed there against a
synthetic release (download, SHA-256 verification, extraction, version check,
install, user `PATH` write, checksum failure, uninstall, dry run, offline
`-From`). It has still not been run against a real released binary or under
Windows PowerShell 5.1 — see `docs/windows.md`.

PowerShell parity with the Unix installer: `-DryRun`, `-From <archive>` and
`-Sums <file>` work the same way, including checksum verification before any
write.


## When the installer cannot help

- **No asset for your platform.** Build from source:

  ```bash
  git clone https://github.com/ecocee/Kode.git
  cd Kode
  cargo build --release -p kode-cli
  export PATH="$PWD/target/release:$PATH"
  kode doctor
  ```

- **A version that does not exist.** The installer prints the release URL it
  tried. Tags are listed at
  <https://github.com/ecocee/Kode/releases>.
- **A checksum mismatch.** Nothing was installed. Retry; if it persists, do not
  run the archive and report it as a security issue per `SECURITY.md`.
- **A proxy or mirror.** `KODE_RELEASES_URL` replaces
  `https://github.com/<repo>/releases/download` and `KODE_API_URL` replaces the
  API root; both must serve the same layout.

## Release asset contract

`.github/workflows/release.yml` publishes exactly:

- `kode-v<tag>-linux-x86_64.tar.gz` and `.deb`
- `kode-v<tag>-macos-arm64.tar.gz`
- `kode-v<tag>-windows-x86_64.tar.gz`
- `SHA256SUMS.txt`, one line per asset, `<sha256>  <name>` (a `*` before the
  name is accepted, as `sha256sum` writes in binary mode)

A tarball uses one of two layouts, and both installers accept either:

- **Self-contained SDK:** `bin/kode` (or `bin/kode.exe`) beside `bin/kode-codegen`,
  the LLD flavour for the platform, `lib/libLLVM.*`, `VERSION` and `README.md`,
  `CHANGELOG.md`, `LICENSE`. The compiler finds its bundled backend and linker
  from its own location, so it does not need clang or an LLVM installation.
- **Single binary:** `kode` (or `kode.exe`) at the root with the three documents.
  The released compiler then asks the machine for clang 15+ and a C linker.

The installer links `bin/kode` when it exists and `kode` otherwise, and copies
the whole archive either way, so the bundled tools stay beside the compiler.
`docs/releasing.md` is the same contract from the release side; changing either
one requires the other.
