# Releasing

## CI/CD structure

- `ci.yml` — primary CI: formatting, lint, build, tests, status page, selfhost gates,
  bundled conformance, size budgets, and the Unix/Windows installer E2E jobs.
- `packs.yml` — runtime pack builds, integrity gate, bundled SDK conformance, native
  conformance, size budgets.
- `dco.yml` — DCO sign-off check on pull requests.
- `release.yml` — versioned builds, packaging, checksums, signing, provenance, and
  GitHub Releases (triggered by `v*` tags or manual dispatch).

All third-party actions are pinned to immutable commit SHAs; workflow permissions are
least-privilege.

The compiler is one self-contained binary, so a release is a set of those
binaries plus notes. Nothing is installed at run time.

## Cut a release

1. **Green suite on all three platforms.** `.github/workflows/ci.yml` runs
   `cargo build --workspace`, `cargo test --workspace` with `KODE_LEAK_CHECK=1`,
   and a conformance smoke test on Linux, macOS and Windows (MinGW-w64).
   The Windows job runs on the release commit, but binaries are still mostly not
   run by hand on Windows; keep Windows labelled preview and say in the notes if
   a platform job is not green.
2. **Version.** Update `[workspace.package].version` and the separate version
   contracts in `[workspace.metadata.kode]` in the root `Cargo.toml`, then run
   `python3 scripts/version.py --check`. Do not update historical release
   records, ADRs, audits or benchmark snapshots. A patch release fixes bugs; a
   minor release may add syntax. Language changes also need an ADR in
   `docs/adr/`. Update any active docs the check names, and keep
   `tools/installer/Cargo.toml` in sync. See [VERSIONING.md](../VERSIONING.md).
3. **Changelog.** Add a section to `CHANGELOG.md` with `Added`, `Changed` and
   `Fixed`. It becomes the release body.
4. **Tag.** `git tag v<version> && git push origin v<version>`. The same tag
   starts a manual run (`gh workflow run release.yml -f tag=v<version>`); the
   `tag` input needs the leading `v`, because the jobs check out that ref. The release
   workflow (`.github/workflows/release.yml`) builds on two machines — Linux
   x86-64 and macOS arm64 — and a third job publishes both sets with one merged
   checksum file. Each artifact also carries the source files (README, CHANGELOG,
   LICENSE) next to the binary.

   | Platform | Release files | Status |
   |---|---|---|
   | Linux x86-64 | `kode-<version>-linux-x86_64.tar.gz`, `kode-<version>-linux-x86_64.deb` | **built by CI** |
   | macOS Apple silicon (arm64) | `kode-<version>-macos-arm64.tar.gz` (ad-hoc signed) | **built by CI** |
   | Windows x86-64 | `kode-<version>-windows-x86_64.tar.gz` (contains `kode.exe`) | **built by CI**, never run by hand |
   | Windows x86-64 SDK | `kode-<version>-windows-x86_64-sdk.zip` | not published yet (build deferred) |
   | Windows x86-64 installer | `Kode-Setup.exe` | **built by CI**, installs the tarball, then offers clang and MinGW-w64 with winget |
   | Linux aarch64 | `kode-<version>-linux-aarch64.tar.gz`, `.deb` | planned |
   | macOS Intel | `kode-<version>-macos-x86_64.tar.gz` | planned |

   Every published binary is smoke-tested **before** it is packaged, on the
   machine that built it: `kode doctor`, a `--version` that matches the tag, and
   `kode run` on a hello-world program. The macOS tarball is also a plain
   `tar.gz` of the same layout as Linux, so `tar -xzf` is the whole install.

5. **Check one artifact by hand.** Unpack it, run `kode --version`,
   `kode doctor`, and compile a program that uses the standard library. A
   release is published only after that.

   On Linux you can also install the `.deb` and run the compiler directly:
   `sudo dpkg -i kode-<version>-linux-x86_64.deb`, or via
   `apt install ./kode-<version>-linux-x86_64.deb`. The file name carries the tag
   (`v<version>`), like the tarball; only the version inside the package drops the
   `v`, because dpkg version strings must start with a digit.

## Why installers, not one universal download

`kode` is native code that links a native runtime archive, so a binary is tied to
its operating system and architecture. That is the same trade the Go and Zig
toolchains make: no VM, no shared runtime, nothing to install alongside it.

Installers are the same shape other native toolchains ship: a tarball you unpack
and a `.deb` you install on Linux, a `.tar.gz` on macOS, and a `.tar.gz` of
`kode.exe` on Windows. We deliberately do **not** ship `.dmg`/`.pkg`: they would
need an Apple Developer ID and notarization ($99/yr) to open cleanly, and the
tarball plus one-line `install.sh` (curl) path triggers no Gatekeeper prompt and
needs no Apple account. The macOS binary is ad-hoc signed (`codesign --sign -`)
so Apple Silicon executes it.

On Windows the same free path applies: the `.tar.gz` plus the one-line
`install.ps1` (Invoke-WebRequest) sets no Mark-of-the-Web, so `kode.exe` runs
without a SmartScreen prompt.

`Kode-Setup.exe` is built and published with every release. It installs the
published `kode-<version>-windows-x86_64.tar.gz`, verifies it against the
release's `SHA256SUMS.txt`, and places `kode.exe` in
`%LOCALAPPDATA%\Programs\Kode\bin`. When a managed SDK asset
(`kode-v<version>-windows-x86_64-sdk.zip`) is published, the same installer
prefers it automatically and runs `kode doctor`; with the tarball it confirms
`kode --version` instead, because that archive has no backend or linker.

The managed SDK build is deferred until it can be validated on a Windows host.
The speculative `tools/llvm/build-windows.sh` and
`tools/kode-codegen/build-windows.sh` scripts and the gated `windows-sdk` job
were removed. `KODE_SDK_ARCHIVE` (with optional `KODE_SDK_SHA256`) still
exercises the SDK pipeline locally.

## Checksums and the installer contract

Each build machine writes `SHA256SUMS-<platform>.txt` for the files it produced
(`sha256sum` on Linux, `shasum -a 256` on macOS), and the publish job merges
them into one `SHA256SUMS.txt` for the release. Find a specific file with
`grep kode-<version>-<platform> SHA256SUMS.txt`, then verify with
`shasum -a 256 -c SHA256SUMS.txt` on macOS or `sha256sum -c` on Linux.

Every release also carries a GitHub build-provenance attestation for each
artifact (verifiable with `gh attestation verify <file> --repo ecocee/Kode`)
and, when `COSIGN_PRIVATE_KEY` is configured, a cosign signature of
`SHA256SUMS.txt` (`SHA256SUMS.txt.sig` + `.cert`).

The one-line installers (`install.sh`, `install.ps1`) are a consumer of this
layout, not a second convention. They require, for every release:

- the tag to contain `kode-<tag>-<os>-<arch>.tar.gz` for each published
  platform, with the tag including its leading `v` (`kode-v<version>-...`);
- `SHA256SUMS.txt` at the release root, listing every asset by file name;
- the archive root to hold either the single binary (`kode` / `kode.exe`) plus
  `README.md`, `CHANGELOG.md` and `LICENSE`, or the self-contained SDK layout
  (`bin/kode` beside `bin/kode-codegen`, the platform's LLD flavour and
  `lib/libLLVM.*`). The installers accept both and link `bin/kode` when present.

The installers accept both `hash  name` and `hash *name` manifest lines, verify
before extracting, and check that the extracted compiler reports the tag's
version before putting it on `PATH`. A release that renames an asset, drops it
from the manifest, or nests the binary in a directory breaks the installers;
`docs/guides/install.md` documents the same contract from the user's side, so change
the two together.

## What a release does not include

- A package registry. Dependencies are `path` dependencies today; see
  `docs/adr/0025-git-dependencies.md` for the order of work.
- A cross-compilation sysroot. Build on the platform you ship, as the matrix does.
- **A self-contained SDK archive published automatically.** `tools/sdk/build.sh`
  produces one from a checkout, and both installers can install it, but the
  release matrix still publishes the single-binary layout: a Linux SDK needs a
  glibc sysroot pack, Windows needs a COFF sysroot pack for `lld-link` (the
  `aws-lc` blocker is resolved — `kode-rt` now uses `ring`), and macOS still
  links against the machine's SDK. Until those are solved, the released
  compiler keeps needing clang 15+ and a C linker. The full audit, measurements
  and plan are in `docs/audits/llvm-distribution-windows.md`.
