# Development

This page is the short developer setup and local check reference. The detailed
testing layers are in [TESTING.md](TESTING.md), contribution rules are in
[CONTRIBUTING.md](../CONTRIBUTING.md), and version/release rules are in
[VERSIONING.md](VERSIONING.md) and [RELEASING.md](RELEASING.md).

## Prerequisites

- Rust 1.91 or newer (the repository pins its toolchain in `rust-toolchain.toml`).
- `clang` 15+ and a C linker (`cc` on macOS/Linux, MinGW-w64 `gcc` on Windows).
- Python 3.9+ for the repository validation scripts. They use only the standard
  library so they run on the oldest CI runner and local machines.

## Setup

```bash
git clone https://github.com/ecocee/Kode.git
cd Kode
cargo build --workspace
./target/debug/kode --version
./target/debug/kode doctor
```

`cargo build --release -p kode-cli` produces the optimized compiler. The
self-hosted front end lives in `selfhost/` and its gates are in
`scripts/selfhost.sh`.

## Repository map

| Path | Purpose |
| --- | --- |
| `crates/kode-syntax`, `kode-sema`, `kode-mir`, `kode-llvm` | compiler pipeline |
| `crates/kode-rt` | C-ABI runtime linked into programs |
| `crates/kode-cli` | `kode` command, LSP, formatter and docs generator |
| `crates/kode-target`, `kode-toolchain`, `kode-link` | target selection, toolchain discovery, linking |
| `selfhost/` | Kode port of the front end and MIR walk (no code generator yet) |
| `tests/` | run-pass, compile-fail, compile-pass, std and integration tests |
| `fuzz/` | cargo-fuzz targets for compiler stages |
| `benchmarks/` | reproducible benchmark harness and report |
| `docs/` | specifications, ADRs, guides, architecture, operations |
| `examples/` | programs compiled by the test suite |
| `scripts/` | version, status, docs, self-host, fuzz and release helpers |

## Local checks

Run the same checks CI runs before opening a pull request:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
./target/debug/kode fmt examples tests/run-pass --check
./scripts/check-doc-examples.py
./scripts/status.sh --check
python3 scripts/version.py --check
python3 scripts/site_status.py --check
python3 scripts/check-links.py
```

For changes that affect lowering or the self-hosted port, also run
`./scripts/selfhost.sh all`. Fuzz smoke and sanitizer runs are described in
[TESTING.md](TESTING.md).

## Editing versions and releases

Do not hand-edit version numbers in multiple files. Change the root `Cargo.toml`
metadata and run the generators/validator described in
[VERSIONING.md](VERSIONING.md). Release steps are in
[operations/releasing.md](operations/releasing.md).

## Documentation

Documentation changes land with the code they describe. Follow
[guides/documentation-conventions.md](guides/documentation-conventions.md), and
run `python3 scripts/check-links.py` plus `./scripts/check-doc-examples.py`.
