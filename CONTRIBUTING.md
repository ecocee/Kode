# Contributing

Thanks for helping. Kode is a compiler, so the bar for a change is that the tests
prove it — not that it looks right.

Participation is covered by the [Code of Conduct](CODE_OF_CONDUCT.md). Report
security problems privately, per [SECURITY.md](SECURITY.md), never in a public
issue. The names "Kode" and "Ecocee" are not licensed with the code; see
[TRADEMARKS.md](TRADEMARKS.md).

## Set up

- Rust 1.91 or newer, and a C compiler (`cc`). The backend asks `clang` 15 or
  newer for an object file, or the program named in `KODE_CLANG`.
- `cargo build --workspace` builds the compiler and the runtime;
  `cargo test --workspace` runs the conformance suite with the leak checker on.
- `./target/debug/kode` is the compiler you just built; `cargo build --release`
  makes the fast one.

## Workflow: from fork to pull request

1. **Fork** the repository on GitHub, then clone your fork:

   ```bash
   git clone https://github.com/<you>/Kode.git
   cd Kode
   ```

   Add the upstream remote once, so you can rebase on a current `main`:

   ```bash
   git remote add upstream https://github.com/ecocee/Kode.git
   ```

2. **Build** the compiler and runtime:

   ```bash
   cargo build --workspace
   ./target/debug/kode --version
   ```

3. **Run the tests** once before changing anything, so a failure you meet later
   is yours and not the tree's:

   ```bash
   cargo test --workspace
   ```

4. **Branch** by intent, from a current `main`:

   ```bash
   git fetch upstream
   git switch -c feat/my-feature upstream/main
   ```

   | Prefix | Use it for |
   | --- | --- |
   | `feat/` | a new language feature |
   | `fix/` | a compiler or runtime bug |
   | `docs/` | documentation |
   | `perf/` | a performance change, with before and after numbers |
   | `refactor/` | internal restructuring with no behaviour change |
   | `test/` | testing improvements |
   | `release/` | release preparation |
   | `ci/` | GitHub Actions and tooling |

5. **Make one focused change.** If you think it needs a rewrite of a subsystem,
   open an issue first and say what you want to do — a design change is cheaper
   to discuss than to review. `AGENTS.md` lists what needs a maintainer decision
   (the memory model, the binary model, the backend, new syntax).

6. **Add the regression test** that would fail without your change. A feature
   starts as `tests/run-pass/<name>.kode` plus `<name>.out`; something that must
   be rejected starts as `tests/compile-fail/<name>.kode` plus `<name>.err`
   holding the error code.

7. **Validate** everything CI will check:

   ```bash
   cargo clippy --workspace --all-targets -- -D warnings
   cargo fmt --all --check
   cargo test --workspace
   ./target/debug/kode fmt tests/run-pass examples --check
   ./scripts/status.sh --check
   ./scripts/selfhost.sh all      # only if the change touches what is lowered
   ```

8. **Sign off** every commit with `git commit -s`. The DCO section below explains
   what the line certifies. There is no automated DCO check in CI today, so a
   missing line is caught in review; do not leave it for the reviewer to find.

9. **Push** the branch to your fork and open a pull request against
   `ecocee/Kode:main`. Fill in the template: what changed, which test proves it,
   and what you could not check.

   ```bash
   git push -u origin feat/my-feature
   gh pr create \
     --repo ecocee/Kode \
     --base main \
     --head <your-github-name>:feat/my-feature \
     --title "feat: describe the change" \
     --body "Summary, tests and validation results."
   ```

   Without `gh`, open the pull request in the browser from the link `git push`
   prints. Never push to `main`; `main` is protected and refuses it.

10. **Address the review.** Push more commits to the same branch; the pull
    request updates itself and CI re-runs. Do not force-push unless a reviewer
    asks for it, because it discards the comments' context.

11. **Expect review, not silence.** One maintainer works through pull requests
    in the order they arrive, at under ten hours a week, so expect days. A small
    pull request with a test is reviewed long before a large one without.

### Working in this repository directly

The same rules apply to the maintainer and to AI agents, which cannot push to
`main` at all:

```bash
git fetch origin
git switch main
git pull --ff-only origin main
git switch -c docs/example-change
# ... make the change ...
git push -u origin docs/example-change
gh pr create --repo ecocee/Kode --base main --head docs/example-change \
  --title "docs: example change" --body "Summary and validation results."
```

A change is finished when its branch is pushed and its pull request is open.
Merging, approving, releasing and publishing are separate, deliberate steps.

### Where help is useful

- **Compiler:** diagnostics, lowering and the self-hosted port under `selfhost/`.
- **Runtime:** `crates/kode-rt/` — strings, lists, maps, JSON, HTTP, TLS, Postgres.
- **Standard library:** a new builtin needs a row in `kode-sema/src/std_fns.rs`, a
  runtime function, a MIR arm and a run-pass test.
- **Bugs:** a failing `.kode` program in the issue is worth more than a
  description, and becomes the regression test.
- **Performance:** `benchmarks/` has the harness; a change needs before and after
  numbers from `benchmarks/run.sh`, not an argument.
- **Documentation and examples:** a guide that no longer matches the compiler is
  a bug report; `examples/` programs are compiled by the test suite.
- **Editors:** `kode lsp` and the VS Code extension's grammar, snippets and
  client.
- **Platforms:** running the suite on a machine the CI matrix does not cover is
  useful evidence; `docs/reference/platforms.md` says what is tested where.

Proposing an idea before implementing it is normal here. Open an issue with the
problem, the smallest design you have in mind, and the test you would write; the
answer will be a decision or a request for an ADR, not silence.

## Before you open a pull request

1. Add a test for what you change (`AGENTS.md`, rule 1). A feature starts as a
   `.kode` file with a `.out` beside it in `tests/run-pass/`; something that must
   be rejected starts as a `.kode` file with a `.err` holding the error code in
   `tests/compile-fail/`.
2. Keep a file under about 500 lines and split by idea.
3. A language change needs a short ADR in `docs/adr/`.
4. Update the docs the change touches in the same commit (`README.md`,
   `CHANGELOG.md`, `docs/planning/PLAN-v1.md`, the relevant `docs/reference/spec/` chapter).
5. Format and lint: `cargo fmt --all`, `cargo clippy --workspace`, and
   `./target/debug/kode fmt --check <the files you changed>`.
6. One idea per pull request. Ask before touching the memory model, the binary
   model or the backend: `AGENTS.md` lists what needs a maintainer decision.

## Branches

Two branches are long-lived, and everything else is short-lived:

- `main` — the Rust compiler that ships releases. Runtime, CLI, docs and release
  work targets it.
- `next/selfhost` — the Kode-written compiler in `selfhost/`, with the gates in
  `scripts/selfhost.sh`. Self-hosting work targets it until the port can build
  itself. It was renamed from `selfhost/harness-tier1`, which still points at the
  same history.

Feature branches are named by intent and deleted after merge: `feat/<feature>`,
`fix/<issue>`, `perf/<optimisation>`, `test/<coverage>`, `docs/<topic>`,
`refactor/<area>`, `ci/<workflow>`, and `release/<version>` when a maintenance
line is needed. Name a branch after the work, never after a compiler stage.

`main` is protected: direct pushes are refused, history must be linear, and a
pull request is required. Squash merging is the only merge method enabled, so a
branch lands as one commit on `main` and its head branch is deleted.

## The self-hosted compiler

Much of the current work lives in `selfhost/`: a port of the compiler written in
Kode and compared with the Rust compiler byte for byte.
`docs/planning/PLAN-self-hosting.md` is the plan.

```bash
./scripts/selfhost.sh all   # every gate: parse, check, mir, run, modules, own, report, corpus
./scripts/selfhost.sh mir   # just the MIR dump comparison
./target/debug/kode fmt selfhost/*.kode
```

A Rust change that alters what the compiler lowers must keep those gates green;
that is what keeps the port trustworthy.

## Review

- One maintainer, under ten hours a week: expect days, not minutes, and a small
  pull request is reviewed long before a large one.
- CI must be green: build, clippy with `-D warnings`, tests with
  `KODE_LEAK_CHECK=1`, conformance, `kode fmt --check`, the selfhost gates and
  the third-party notices check.
- There are no per-file license headers, and new files should not add any: the
  license is [LICENSE](LICENSE).
- AI assistance is welcome. The human who submits the change signs the DCO and is
  responsible for what the tool produced; an agent commits under its operator's
  identity, never as itself.
- A dependency change needs `python3 scripts/third-party-notices.py` run in the
  same commit, so the notices that ship in a release stay true.

## Licensing of contributions

Contributions are accepted under the Apache License 2.0, the license this project
already uses. Per [Section 5 of the license](LICENSE) ("Submission of
Contributions"), unless you explicitly state otherwise, any contribution you
intentionally submit for inclusion in this project is licensed under the terms
and conditions of Apache-2.0, with no additional terms or conditions.

You keep the copyright in your contribution. You grant the project the copyright
and patent licenses in Sections 2 and 3, on the same terms as everyone else.
There is no separate CLA to sign.

## Sign off every commit (DCO)

Every commit must carry a `Signed-off-by` line. It is the Developer Certificate
of Origin, version 1.1 (<https://developercertificate.org/>): by adding it you
certify that you wrote the change, or that you have the right to submit it under
the project's license.

Add the line with `git commit -s` (`-s` is short for `--signoff`), which appends:

```text
Signed-off-by: Your Name <you@example.com>
```

The name and email must match the commit author and must be a real identity you
can be reached at — no pseudonyms, no shared accounts, no `Signed-off-by` on
someone else's behalf.

For commits you have already made:

```bash
git commit --amend -s --no-edit     # the last commit
git rebase --signoff origin/main    # every commit on the branch
```

The line is required on every commit in a pull request and is checked in review.
No workflow enforces it yet; when one is added it will fail a pull request whose
commits lack the line, and report a sign-off that names someone other than the
author as a warning so it can be explained.
