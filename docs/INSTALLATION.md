# Installation

The full task guide is [guides/install.md](guides/install.md). This page states
the supported entry points and prerequisites.

## One-line setup

macOS or Linux (installs the compiler, `clang` and the linker, then runs
`kode doctor`):

```bash
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/setup.sh | sh
```

Windows preview, PowerShell (installs the compiler and offers LLVM/MinGW-w64
through winget):

```powershell
irm https://raw.githubusercontent.com/ecocee/Kode/main/setup.ps1 | iex
```

If `clang` and a C linker are already present, use `install.sh` or `install.ps1`
to install only the compiler. Pin a release with `--version <version>` (or
`-Version` on Windows), upgrade with `--update`, and remove with `--uninstall`.
Both scripts verify the release checksum before installing anything.

## Prerequisites

| Platform | Status | Requirements |
| --- | --- | --- |
| macOS 14+, arm64 | supported | Xcode Command Line Tools or `clang` 15+ and `cc` |
| Linux x86-64 (glibc) | supported | `clang` 15+ and a C linker; musl/Alpine is refused |
| Linux arm64 (glibc) | supported | build from source or use a runtime pack; no published archive yet |
| Windows x86-64 | preview | MinGW-w64 `gcc` and `clang` 15+; binary is unsigned |

Building from source needs Rust 1.91 or newer. See
[guides/toolchain.md](guides/toolchain.md), [guides/getting-started.md](guides/getting-started.md)
and [reference/platforms.md](reference/platforms.md).

Check an install with:

```console
$ kode --version
$ kode doctor
```
