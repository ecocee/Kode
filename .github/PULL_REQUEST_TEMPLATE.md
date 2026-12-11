## Summary

<!-- One or two sentences: what was wrong or missing, and what this change does about it. -->

## Change type

- [ ] Language feature (`feat/`)
- [ ] Compiler or runtime fix (`fix/`)
- [ ] Performance (`perf/`, with before and after numbers)
- [ ] Refactor (`refactor/`, no behaviour change)
- [ ] Tests (`test/`)
- [ ] Documentation (`docs/`)
- [ ] Release preparation (`release/`)
- [ ] CI or tooling (`ci/`)

## Tests added or updated

<!-- Name the test that would fail without this change. -->

- [ ] Added or updated a test (`tests/run-pass/`, `tests/compile-fail/`, or a Rust test)
- [ ] If behaviour changed: `CHANGELOG.md` and the matching `docs/reference/spec/` chapter are updated
- [ ] If this is a language change: an ADR in `docs/adr/` is included

## Validation commands

<!-- Paste the commands you ran and their result. Do not tick a box you did not run. -->

- [ ] `cargo build --workspace`
- [ ] `cargo test --workspace`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo fmt --all --check`
- [ ] `./target/debug/kode fmt --check <files changed>`
- [ ] `./scripts/status.sh --check` (if the tree's file or test counts changed)
- [ ] `./scripts/selfhost.sh all` (if the change touches what the compiler lowers)

## Compatibility and regression risks

<!-- What could break for existing programs or editors? Mention `--format=json` output, `kode fmt` stability, ABI, or the memory model if any is touched. Write "none" when it is true. -->

## Documentation updates

- [ ] None needed
- [ ] `README.md`, `CHANGELOG.md` or `docs/` updated in this PR

## DCO sign-off

- [ ] Every commit has a `Signed-off-by` line (`git commit -s`)

## Related issues

<!-- "Fixes #123", "Refs #456", or "None". -->

## Reviewer notes

<!-- Trade-offs, open questions, or anything you deliberately left out. -->
