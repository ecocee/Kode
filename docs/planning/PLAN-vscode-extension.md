# Plan: the VS Code extension in this repository

Status: **proposal, not started.** Nothing was moved, and no publishing
credentials were used or requested.

## Where things stand

The extension is its own repository, `ecocee/kode-lsp`, checked out into
`kode-lsp/` here. That folder is not part of this repository: `git status` lists
it as untracked, and a fresh clone of `ecocee/Kode` does not contain it.

| Fact | Value |
| --- | --- |
| Version | 0.1.7 (`kode-lsp/package.json`) |
| Commits | 5, from the grammar alone to "run `kode lsp` for diagnostics, hover and formatting" |
| Tests | `npm test` — 7 checks over the manifest, grammar, snippets and files it contributes |
| Release | `.github/workflows/publish.yml`, on a `v*` tag: `vsce package`, `vsce publish --oidc`, upload the VSIX to the GitHub release |
| Marketplace | `ECOCEE.kode` exists, with an older description that advertises macros, `async` and `::` paths this language does not have |
| Compiler coupling | none beyond `kode lsp` on stdio; the extension finds the binary by `kode.server.path` or `PATH` |

The compiler side needs nothing from the extension's location: `kode lsp` is
already tested in `crates/kode-cli/tests/lsp.rs`, including the debounce added in
this stage.

## Options

| Option | History | Contributor clone | Release workflow |
| --- | --- | --- | --- |
| Subtree merge into `editors/vscode/` | preserved | one clone | must move to this repo's workflows |
| Submodule in `editors/vscode/` | stays in the other repo | needs `--recurse-submodules` | stays where it is |
| Copy the files in | lost | one clone | must move, no history to compare against |
| Leave it separate, sync the docs | stays | unchanged | unchanged |

## Recommendation

Subtree merge into `editors/vscode/`, with the publish workflow moved to
`.github/workflows/extension.yml` on `extension-v*` tags. That gives one place to
change the grammar and the language, one CI run that tests both, and a release
process that cannot drift from the compiler again.

The tag prefix matters: `v*` in this repository already means a compiler release.

## Why it is not done yet

`vsce publish --oidc` publishes as the `ECOCEE` publisher through trusted
publishing, and that trust is configured between the Marketplace and the
repository that runs the workflow. Moving the workflow to this repository
therefore needs the publisher configuration updated in the Marketplace account
first — a credentialed, once-per-move step I do not have and was told not to
use. Doing the move before that would produce a release process that fails on its
first tag, which is exactly the risk this stage was told to stop at.

Two smaller unknowns: the imported commits bring other authors into this
repository's history, and the old repository has to be archived in a way that
keeps its tags readable.

## Steps, once approved

1. Import the history without rewriting it:

   ```bash
   git subtree add --prefix editors/vscode https://github.com/ecocee/kode-lsp.git main
   ```

2. Move `kode-lsp/.github/workflows/publish.yml` to
   `.github/workflows/extension.yml`, change its trigger to `extension-v*`, and
   keep the tag/`package.json` version check it already has.
3. Add an `extension` job to `.github/workflows/ci.yml`:

   ```yaml
   extension:
     runs-on: ubuntu-latest
     steps:
       - uses: actions/checkout@v4
       - uses: actions/setup-node@v4
         with: { node-version: 22, cache: npm, cache-dependency-path: editors/vscode/package-lock.json }
       - run: npm ci
         working-directory: editors/vscode
       - run: npm test
         working-directory: editors/vscode
   ```

4. Re-authorize the `ECOCEE` publisher for trusted publishing from this
   repository, then publish once from a `extension-v*` tag and confirm the
   listing shows the current description and feature list.
5. Replace the Marketplace listing's copy with the extension README, which
   describes what exists today, and archive `ecocee/kode-lsp` with a pointer to
   `editors/vscode/`.
6. Update [editors.md](../guides/editors.md), which currently says the extension is its own
   repository, and `docs/README.md` if the path changes the "where to change it"
   table in `AGENTS.md`.

## What this blocks

Nothing in the other stages. The LSP server, its diagnostics, its tests and the
editor documentation live in this repository and are finished; only the
extension's own home, its CI job and its publish path wait on the decision above.
