# Releasing

The canonical release instructions are
[operations/releasing.md](operations/releasing.md). This page is a pointer for
the top-level documentation map.

Before tagging:

1. Run the full CI checks locally (see [DEVELOPMENT.md](DEVELOPMENT.md)).
2. Update the version contracts in the root `Cargo.toml` and sync the installer
   as described in [VERSIONING.md](VERSIONING.md).
3. Run `python3 scripts/version.py --check`, `./scripts/status.sh`,
   `python3 scripts/site_status.py` and add the changelog entry.
4. Tag `v<version>` after CI is green and publish with
   `.github/workflows/release.yml`.

The release workflow builds Linux x86-64, macOS arm64 and Windows x86-64
artifacts, smoke-tests them, merges checksums and attaches provenance. Windows
remains a preview target.
