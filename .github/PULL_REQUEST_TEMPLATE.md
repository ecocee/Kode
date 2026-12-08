## What this changes

<!-- One or two sentences. What was wrong or missing, and what the change does about it. -->

## Why

<!-- The problem, the issue number if there is one, or the measurement that motivated it. -->

## Tests

<!-- Name the test that would fail without this change. -->

- [ ] Added or updated a test (`tests/run-pass/`, `tests/compile-fail/`, or a Rust test)
- [ ] `cargo test --workspace` passes locally
- [ ] If behaviour changed: `CHANGELOG.md` and the matching `docs/spec/` chapter are updated
- [ ] If this is a language change: an ADR in `docs/adr/` is included

## Checks

- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo fmt --all --check`
- [ ] `./target/debug/kode fmt --check <files changed>`
- [ ] `./scripts/status.sh --check` (if the tree's file or test counts changed)
- [ ] `./scripts/selfhost.sh all` (if the change touches what the compiler lowers)

## Sign-off

- [ ] Every commit has a `Signed-off-by` line (`git commit -s`)

## Notes for the reviewer

<!-- Trade-offs, open questions, or anything you deliberately left out. -->
