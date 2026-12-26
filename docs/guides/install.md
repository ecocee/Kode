# Installing Kode

Kode installs with one line. The script downloads the release for your machine,
checks it against the published checksum, and puts `kode` on your `PATH`.

## Install

**macOS or Linux** — in a terminal:

```bash
curl -fsSL https://kode.ecocee.in/setup.sh | sh
```

**Windows (Preview)** — in PowerShell:

```powershell
irm https://kode.ecocee.in/setup.ps1 | iex
```

That is the whole setup. `setup` installs Kode, installs the `clang` it needs
(the Xcode Command Line Tools on macOS, `clang` plus a C linker on Linux, LLVM
and MinGW-w64 through winget on Windows), and runs `kode doctor`. On macOS,
click **Install** when Apple asks for the Command Line Tools; on Windows,
accept the permission prompt for LLVM.

If `clang` and a C linker are already installed and you only want the compiler,
use `https://kode.ecocee.in/install.sh` (`https://kode.ecocee.in/install.ps1` on
Windows) instead of `setup`.

On Windows, **`Kode-Setup.exe`** (the download button on the repository page) is
the same setup in a window: it installs the compiler, then offers LLVM
(`clang`) and MinGW-w64 (`gcc`) through winget, points `KODE_CLANG` and
`KODE_CC` at them, and runs `kode doctor` before it closes.

## Check it worked

```console
$ kode --version
kode 0.3.17
$ kode doctor
```

`kode doctor` prints the compiler, backend, linker, runtime ABI and package
state, and compiles a three-line program to prove the pieces work together. If
something is missing it names the piece, which makes it the first command to run
when a build fails.

Then try a program:

```console
$ printf 'print("hello")\n' > hello.kode
$ kode run hello.kode
hello
```

## Uninstall

**macOS or Linux:**

```sh
curl -fsSL https://kode.ecocee.in/install.sh | sh -s -- --uninstall
```

If installed via `.deb`, use `sudo apt remove kode`.

**Windows (PowerShell):**

```powershell
& ([scriptblock]::Create((irm https://kode.ecocee.in/install.ps1))) -Uninstall
```

If installed via `Kode-Setup.exe`, uninstall **Kode** from **Windows Settings → Apps → Installed apps**.

## Where it installs

| | macOS / Linux (`install.sh`) | Windows (`install.ps1`) |
|---|---|---|
| Compiler | `~/.local/share/kode/versions/<tag>/kode` | `%LOCALAPPDATA%\Kode\versions\<tag>\kode.exe` |
| Command | `~/.local/bin/kode` (symlink) | `%LOCALAPPDATA%\Kode\bin\kode.exe` (copy) |
| Docs | `README.md`, `CHANGELOG.md`, `LICENSE` beside the binary | same |

Each version gets its own `versions/<tag>` directory, so upgrading never removes
the version that was working. `KODE_INSTALL_DIR` and `KODE_BIN_DIR` (or
`--prefix` / `--bin-dir`, `-InstallDir` / `-BinDir`) move the two directories.

If the bin directory is not on `PATH`, the installer appends one marked block
(`# >>> kode installer >>>`) to the file your login shell reads: `~/.zshrc`,
`~/.bashrc`, `~/.bash_profile`, fish's `config.fish`, or `~/.profile`. It is
written once and removed by `--uninstall`. Windows writes the user `Path`
variable and the current session. An already-open terminal keeps its old `PATH`,
so start a new one.

When the release is the self-contained SDK, the install directory also holds
`bin/kode-codegen`, the LLD flavour and `lib/libLLVM.*`, and `kode` uses them
instead of asking the machine for clang.

## Versions, upgrades, uninstall

```bash
# the latest release (the default)
curl -fsSL https://kode.ecocee.in/install.sh | sh

# a specific tag, with or without its leading v
curl -fsSL https://kode.ecocee.in/install.sh | sh -s -- --version 0.3.17

# upgrade what is installed
curl -fsSL https://kode.ecocee.in/install.sh | sh -s -- --update

# remove the command, the version directory and the PATH block
curl -fsSL https://kode.ecocee.in/install.sh | sh -s -- --uninstall
```

```powershell
& ([scriptblock]::Create((irm https://kode.ecocee.in/install.ps1))) -Version 0.3.17
& ([scriptblock]::Create((irm https://kode.ecocee.in/install.ps1))) -Update
& ([scriptblock]::Create((irm https://kode.ecocee.in/install.ps1))) -Uninstall
```

`KODE_VERSION` sets the same value as `--version` for scripted installs. The
default, `latest`, comes from the GitHub API; if that is rate-limited the
installer follows the `/releases/latest` redirect, and if both fail it stops and
asks for `--version`. Any published tag works, including prereleases such as
`0.4.0-rc1`. Uninstall never removes your programs or shell history, and both
installers refuse system locations (`/`, `/home`, a drive root, your home
directory), so a mistyped prefix cannot delete anything else.

## Checksums

Every release carries a `SHA256SUMS.txt` with one `<sha256>  <name>` line per
asset. The installer verifies the archive before extracting anything, and checks that
the extracted compiler runs and reports the requested version before linking it
into `PATH`; a failed check leaves the previous installation untouched. To
verify by hand:

```bash
curl -fsSLO https://github.com/ecocee/Kode/releases/download/v0.3.17/kode-v0.3.17-macos-arm64.tar.gz
curl -fsSLO https://github.com/ecocee/Kode/releases/download/v0.3.17/SHA256SUMS.txt
grep macos-arm64 SHA256SUMS.txt | shasum -a 256 -c -     # or sha256sum -c -
```

## Offline install

`--from` installs an archive you already have. It needs `tar` and `shasum` or
`sha256sum`, not `curl`, and never contacts GitHub:

```bash
# on a machine with network access
curl -fsSLO https://github.com/ecocee/Kode/releases/download/v0.3.17/kode-v0.3.17-macos-arm64.tar.gz
curl -fsSLO https://github.com/ecocee/Kode/releases/download/v0.3.17/SHA256SUMS.txt

# copy both files to the offline machine, then
sh install.sh --from ./kode-v0.3.17-macos-arm64.tar.gz
```

The manifest is read from `SHA256SUMS.txt` beside the archive; `--sums <file>`
points somewhere else. Keep the release file name, because the version and
platform are read from it (a renamed file also needs `--version <tag>`). An
archive for another platform is refused before anything is extracted.

## Dry run

`--dry-run` prints what would happen and changes nothing:

```bash
sh install.sh --dry-run
sh install.sh --version 0.3.17 --dry-run
sh install.sh --from ./kode-v0.3.17-macos-arm64.tar.gz --dry-run
sh install.sh --uninstall --dry-run
```

It reports the detected platform, the version and tag, where the archive and
manifest come from, the directories and link it would write, the state of the
`PATH` entry, and which version would be replaced. A local archive's checksum is
verified during the dry run, so a corrupt file is caught before you install it.

## Pinning

The one-liners fetch the installer from `main`, so a fresh install tracks the
default branch. For a reproducible setup, pin the installer revision and the
release:

```bash
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/<commit>/install.sh | sh -s -- --version 0.3.17
```

```powershell
$script = Invoke-RestMethod https://raw.githubusercontent.com/ecocee/Kode/<commit>/install.ps1
& ([scriptblock]::Create($script)) -Version 0.3.17
```

Every release also carries its own copy of both installers, so an air-gapped
install can use the one that shipped with the release.

## Shell completions

```bash
kode completions bash  > ~/.local/share/bash-completion/completions/kode
kode completions zsh   > ~/.zfunc/_kode
kode completions fish  > ~/.config/fish/completions/kode.fish
kode completions powershell | Out-File -Append $PROFILE
```

## Platforms

Assets follow one pattern, `kode-v<version>-<os>-<arch>.tar.gz`:

| Platform | Asset | Published |
|---|---|---|
| macOS arm64 | `kode-v<version>-macos-arm64.tar.gz` | yes |
| Linux x86-64 (glibc) | `kode-v<version>-linux-x86_64.tar.gz` | yes |
| Windows x86-64 | `kode-v<version>-windows-x86_64.tar.gz` (contains `kode.exe`) | yes, preview |
| Debian/Ubuntu x86-64 | `kode-v<version>-linux-x86_64.deb` | yes |
| Linux arm64 | `kode-v<version>-linux-aarch64.tar.gz` | no, build from source |
| Linux musl (x86-64) | target pack `linux-x86_64-musl` | no, `kode target add` |
| macOS x86-64 | `kode-v<version>-macos-x86_64.tar.gz` | no, build from source |

Linux archives are built on Ubuntu 24.04 and need a glibc distribution; musl
(Alpine) is refused with an explanation, because the binary would fail at the
loader. On a platform with no published asset the installer stops and names the
release page instead of downloading something that cannot run.
`sh install.sh --print-platform` prints what the script detected, which is the
fastest way to report a detection bug.

A release is cut from a tagged commit, so the installer delivers that tree, not
the tip of `main`; build from source if you need a change that is not released
yet. Packaged channels are not published: a Homebrew tap and a Scoop manifest
could point at these archives, but the Windows binary is unsigned, so
SmartScreen would still prompt.

## If it goes wrong

- **No asset for your platform.** Build from source:

  ```bash
  git clone https://github.com/ecocee/Kode.git
  cd Kode
  cargo build --release -p kode-cli
  export PATH="$PWD/target/release:$PATH"
  kode doctor
  ```

- **The version does not exist.** The installer prints the URL it tried; tags
  are listed at <https://github.com/ecocee/Kode/releases>.
- **A checksum mismatch.** Nothing was installed. Retry, and if it persists do
  not run the archive; report it per `SECURITY.md`.
- **A proxy or mirror.** `KODE_RELEASES_URL` replaces the download root and
  `KODE_API_URL` the API root; both must serve the same layout.

`install.ps1` uses the `tar.exe` that ships with Windows 10 1803 and later and
needs PowerShell 5.1+. The binary is not code-signed, so SmartScreen may ask
once. The Windows installer is exercised in CI against a synthetic release
(download, checksum, extraction, version check, install, user `PATH`, checksum
failure, uninstall, dry run, offline `-From`). `Kode-Setup.exe` from a published
release has also installed Kode, passed `kode doctor` and built and run hello by
hand on Windows 11. The PowerShell installers (`setup.ps1`, `install.ps1`) have
not been run against a real release or under Windows PowerShell 5.1; see
[windows.md](../reference/windows.md).

## For package maintainers

`.github/workflows/release.yml` publishes `kode-v<tag>-linux-x86_64.tar.gz` and
`.deb`, `kode-v<tag>-macos-arm64.tar.gz`, `kode-v<tag>-windows-x86_64.tar.gz`,
`Kode-Setup.exe`, and `SHA256SUMS.txt` with one `<sha256>  <name>` line per
asset (a `*` before the name is accepted). A tarball uses one of two layouts and
both installers accept either:

- **Self-contained SDK:** `bin/kode` beside `bin/kode-codegen`, the LLD flavour
  for the platform, `lib/libLLVM.*`, `VERSION` and the three documents. The
  compiler needs no clang or LLVM installation.
- **Single binary:** `kode` (or `kode.exe`) at the archive root with the three
  documents. The compiler then asks the machine for clang 15+ and a C linker.

The installer links `bin/kode` when it exists and `kode` otherwise, and copies
the whole archive either way. [releasing.md](../operations/releasing.md) is the same contract
from the release side; change the two together.
