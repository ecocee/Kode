# Versioning

Kode has several independent contracts. They share one machine-readable source,
the root [Cargo.toml](../Cargo.toml), and `python3 scripts/version.py --check`
fails CI when active code, docs or installation instructions disagree with it.

## One source of truth

| Contract | Source | Current value |
| --- | --- | --- |
| Compiler, CLI, standard library and docs | `[workspace.package].version` | `0.3.17` |
| Language version | `[workspace.metadata.kode].language-version` | `0.3` |
| Language specification | `spec-version` | `0.3` |
| Runtime ABI | `runtime-abi` | `0006` |
| Runtime layout tag | `layout-tag-rev` and `layout-tag` | revision `3`, full tag string |
| Release channel | `release-channel` | `stable` |
| Latest stable release | `latest-stable` | `0.3.17` |
| Next development target | `development-target` | `0.4.0-alpha` |
| Minimum package compiler | `minimum-compiler` | `0.3.0` |
| Tested compiler line | `compatible-range` | `0.3.x` |

`workspace.package.version` is inherited by every crate under `crates/`.
`tools/installer/Cargo.toml` is outside the workspace but ships in the same
release, so `scripts/version.py` requires its version to match. The CLI and
package checker read `CARGO_PKG_VERSION`; the runtime exposes the ABI marker and
layout string that are validated against the metadata. Never edit one of these
numbers in isolation.

## What the numbers mean

- **Compiler/CLI/stdlib/docs version** is a semantic version for the toolchain
  release. A patch release fixes bugs; a minor release may add syntax or APIs.
  The workspace version is the version the current tree builds, published as
  `v<version>` at release time and in `CHANGELOG.md`.
- **Latest stable** is the newest published release tag. It can lag the tree
  while `CHANGELOG.md` has an `Unreleased` section. It must not be ahead of the
  development version.
- **Development target** is the next planned release line. It is a target, not a
  claim that every feature planned for it exists.
- **Language and specification versions** are `major.minor`, independent of the
  toolchain patch number. Adding syntax does not automatically bump the language
  version.
- **Runtime ABI** identifies the calling convention and layout the runtime and
  generated code share. It changes only with an accepted ADR that explains the
  break; never bump it just to make numbers match.
- **Historical versions** in `CHANGELOG.md` entries, `docs/adr/`, `docs/audits/`,
  benchmark reports and dated planning pages are records. Leave them as written.

### Current stable vs development tree

`0.3.17` is the latest stable release and the version in the workspace manifest.
The tree also carries fixes and features under `## Unreleased` in
`CHANGELOG.md`. The next target is `0.4.0-alpha`. A checkout between releases is
therefore a development tree that still reports its last version; do not add
unreleased features to the `0.3.17` changelog entry.

## Updating a release

1. Decide whether this is a patch or minor release and update
   `[workspace.package].version`.
2. Update the contracts in `[workspace.metadata.kode]` only if the change
   actually changes them (language/spec version, ABI, layout, channel, stable
   release, development target, compatibility range).
3. Sync `tools/installer/Cargo.toml` and the active version references in
   `README.md`, `docs/STATUS.md`, `docs/site/status.json` (via the generators),
   `docs/assets/banner.svg`, the install/getting-started guides and current
   platform notes.
4. Run the generators and checks:

   ```bash
   ./scripts/status.sh
   python3 scripts/site_status.py
   python3 scripts/version.py --check
   ```

5. Add the new section to `CHANGELOG.md` above older entries. Do not rewrite
   older sections.

## What the validator checks

`python3 scripts/version.py --check` verifies:

- all workspace crates inherit the workspace version, and the installer matches;
- `kode-target` ABI/layout constants and the `kode-rt` ABI marker and layout
  string equal the metadata;
- the CLI and package checker derive their version from `CARGO_PKG_VERSION`;
- `docs/STATUS.md`, `docs/site/status.json`, `README.md`, the banner,
  getting-started/install guides and current platform notes agree with the
  release;
- the latest `CHANGELOG.md` release heading equals `latest-stable`;
- package examples use the current language version;
- installers resolve releases dynamically instead of hardcoding a download URL.

Historical records are deliberately excluded. Run `python3 scripts/version.py
--show` to print the resolved table.
