# Repository restructure

This page tracks the six-phase restructure. Each phase has one branch and one
pull request. A phase starts only after the previous phase merges, because a
later phase moves files that an earlier phase created.

Status: **Phase 0 in review.** Phases 1–5 wait for the merge of the phase before
them.

| Phase | Scope | Branch | PR | Status |
| --- | --- | --- | --- | --- |
| 0 | Decisions, spec 11, link check, boundaries | `docs/restructure-phase-0` | [#41](https://github.com/ecocee/Kode/pull/41) | In review |
| 1 | Documentation hierarchy | `docs/restructure-phase-1` | — | Checklist ready |
| 2 | Test organization | `test/restructure-phase-2` | — | Checklist ready |
| 3 | Runtime subsystems | `refactor/runtime-subsystems` | — | Blocked on phase 2 |
| 4 | Kode-source standard library | `feat/std-source-library` | — | Blocked on phase 3 |
| 5 | Examples and release integration | `chore/examples-release` | — | Blocked on phase 4 |

## Decisions added in phase 0

- ADR 0053: documentation hierarchy and conventions.
- ADR 0054: runtime subsystem organization.
- ADR 0055: test organization.
- ADR 0056: Kode-source standard library architecture.

ADR 0052 is reserved by the open database change (PR #38). ADR 0021 was never
published; the gap is recorded in `docs/adr/README.md`.

## Compatibility

Phase 0 changes no code, no ABI and no language behavior. It adds documents, a
link checker and one CI job. Existing programs, imports and packages are
unchanged.

## How to continue

When phase 0 merges, start phase 1 from the new `main`. Do not base a phase on an
unmerged branch.

---

# Phase 1 checklist — documentation hierarchy

This is the exact plan for `docs/restructure-phase-1`. **Nothing here has been
executed.** Files are moved with `git mv` in one PR. The link checker must pass
before the PR is opened.

## 1. Create the section entry points

Create these new files first. They are the only new content in the PR.

- `docs/guides/README.md`
- `docs/reference/README.md`
- `docs/architecture/README.md`
- `docs/audits/README.md`
- `docs/planning/README.md`
- `docs/operations/README.md`

Each one lists its pages with one sentence each and links to the sibling
sections. `docs/README.md` becomes the top-level map.

## 2. Exact `git mv` list

Run from the repository root. Keep this order so a moved file never points at a
path that does not exist yet.

### Guides

```sh
git mv docs/guides/getting-started.md docs/guides/getting-started.md
git mv docs/guides/install.md docs/guides/install.md
git mv docs/guides/packages.md docs/guides/packages.md
git mv docs/guides/editors.md docs/guides/editors.md
git mv docs/guides/toolchain.md docs/guides/toolchain.md
git mv docs/guides/documentation-conventions.md docs/guides/documentation-conventions.md
```

### Reference

```sh
git mv docs/reference/spec docs/reference/spec
git mv docs/reference/errors docs/reference/errors
git mv docs/reference/cheatsheet.md docs/reference/cheatsheet.md
git mv docs/reference/platforms.md docs/reference/platforms.md
git mv docs/reference/windows.md docs/reference/windows.md
```

### Architecture

```sh
git mv docs/architecture/compiler.md docs/architecture/compiler.md
git mv docs/architecture/mir.md docs/architecture/mir.md
git mv docs/architecture/diagnostics.md docs/architecture/diagnostics.md
git mv docs/architecture/memory-model.md docs/architecture/memory-model.md
git mv docs/architecture/testing.md docs/architecture/testing.md
git mv docs/architecture/self-hosting.md docs/architecture/self-hosting.md
git mv docs/architecture/stdlib-boundaries.md docs/architecture/stdlib-boundaries.md
git mv docs/architecture/memory/safety-audit.md docs/architecture/memory/safety-audit.md
git mv docs/architecture/memory/current.md docs/architecture/memory/current.md
git mv docs/architecture/memory/performance-baseline.md docs/architecture/memory/performance-baseline.md
git mv docs/architecture/memory/regression-history.md docs/architecture/memory/regression-history.md
git mv docs/architecture/memory/findings.md docs/architecture/memory/findings.md
git mv docs/architecture/memory/test-suite.md docs/architecture/memory/test-suite.md
git mv docs/architecture/memory/sanitizers.md docs/architecture/memory/sanitizers.md
```

`docs/architecture/compiler.md` is consolidated into `docs/architecture/compiler.md`
and then removed. Its diagram is short and already present in the compiler page.
Do not keep two architecture pages.

```sh
git rm docs/architecture/compiler.md
```

`docs/architecture/` and `docs/architecture/memory/` disappear after these moves.

### Audits

```sh
git mv docs/audits/repository-audit.md docs/audits/repository-audit.md
git mv docs/audits/llvm-distribution-windows.md docs/audits/llvm-distribution-windows.md
```

`docs/a.md` is untracked. Do not commit it. Delete it locally or move it to
`docs/audits/` with a date and a "snapshot, not current documentation" header.

### Planning

```sh
git mv docs/planning/ROADMAP.md docs/planning/ROADMAP.md
git mv docs/planning/PLAN-v1.md docs/planning/PLAN-v1.md
git mv docs/planning/PLAN-self-hosting.md docs/planning/PLAN-self-hosting.md
git mv docs/planning/SELF_HOSTING_ROADMAP.md docs/planning/SELF_HOSTING_ROADMAP.md
git mv docs/planning/PLAN-production-architecture.md docs/planning/PLAN-production-architecture.md
git mv docs/planning/PRODUCTION_READINESS.md docs/planning/PRODUCTION_READINESS.md
git mv docs/planning/PLAN-vscode-extension.md docs/planning/PLAN-vscode-extension.md
git mv docs/planning/PLAN-website.md docs/planning/PLAN-website.md
git mv docs/planning/PROPOSAL-0.4-language-decisions.md docs/planning/PROPOSAL-0.4-language-decisions.md
git mv docs/planning/plan-fix-http-concurrency.md docs/planning/plan-fix-http-concurrency.md
git mv docs/planning/restructure.md docs/planning/restructure.md
```

### Operations

```sh
git mv docs/operations/releasing.md docs/operations/releasing.md
```

### What does not move

- `docs/README.md` — stays and becomes the map.
- `docs/STATUS.md` — stays. Scripts and the site read this exact path.
- `docs/adr/` — stays. Numbers and filenames never change.
- `docs/site/` — stays. The generator and `status.json` stay in place.
- `docs/assets/` — stays.
- `docs/reference/cheatsheet.md` — delete or fold into `docs/reference/cheatsheet.md`.
  It is 9 lines and duplicates the link. Do not keep a second cheat sheet.

## 3. Exact reference updates

Update these in the same PR as the moves. Line numbers drift, so match the
string, not the line.

### Code and build (a missed path breaks the build or a test)

| File | Change |
| --- | --- |
| `crates/kode-cli/src/explain.rs` | `include_str!` path `../../../docs/reference/errors/index.md` → `../../../docs/reference/errors/index.md` |
| `crates/kode-cli/tests/explain_codes.rs` | `root().join("docs/reference/errors/index.md")` → `docs/reference/errors/index.md` |
| `crates/kode-sema/src/check/item.rs` | help text `docs/planning/ROADMAP.md` → `docs/planning/ROADMAP.md` |
| `crates/kode-rt/Cargo.toml` | comment `docs/audits/llvm-distribution-windows.md` → `docs/audits/llvm-distribution-windows.md` |
| `crates/kode-llvm/B7.md` | `docs/planning/PLAN-v1.md` → `docs/planning/PLAN-v1.md` |
| `crates/kode-llvm/B9.md` | `docs/reference/platforms.md` → `docs/reference/platforms.md` |
| `install.sh` | `docs/guides/install.md` → `docs/guides/install.md` |

### Scripts (a missed path breaks CI or the site)

| File | Change |
| --- | --- |
| `scripts/status.sh` | `docs/reference/spec` → `docs/reference/spec`; `docs/reference/errors/index.md` → `docs/reference/errors/index.md`; `docs/adr` and `docs/STATUS.md` stay |
| `scripts/site_status.py` | `docs/reference/platforms.md` → `docs/reference/platforms.md`; `docs/reference/errors/index.md` → `docs/reference/errors/index.md`; update the `source_of_truth` strings and the `"platforms"` value |
| `scripts/selfhost.sh` | every `docs/planning/PLAN-self-hosting.md` → `docs/planning/PLAN-self-hosting.md` (6 sites) |
| `docs/site/build.sh` | `docs/reference/spec/*.md` → `docs/reference/spec/*.md`; `docs/reference/cheatsheet.md` → `docs/reference/cheatsheet.md`; `docs/guides/editors.md` → `docs/guides/editors.md`; `docs/reference/platforms.md` → `docs/reference/platforms.md`; `docs/reference/errors/index.md` → `docs/reference/errors/index.md`; `docs/adr/*.md` stays |
| `benchmarks/http/tls.md` | `docs/planning/PLAN-v1.md` → `docs/planning/PLAN-v1.md` |
| `benchmarks/leaks/nocycle.kode` | `docs/architecture/memory-model.md` → `docs/architecture/memory-model.md` |

### CI and contribution templates

| File | Change |
| --- | --- |
| `.github/workflows/ci.yml` | comment `docs/planning/PLAN-self-hosting.md` → `docs/planning/PLAN-self-hosting.md`; comment `docs/reference/platforms.md` → `docs/reference/platforms.md`; `docs/STATUS.md` and `docs/site/status.json` stay |
| `.github/workflows/release.yml` | comment `docs/operations/releasing.md` → `docs/operations/releasing.md` |
| `.github/PULL_REQUEST_TEMPLATE.md` | `docs/reference/spec/` → `docs/reference/spec/` |
| `.github/ISSUE_TEMPLATE/feature-request.md` | `docs/adr/` stays |

### Root Markdown

| File | Change |
| --- | --- |
| `README.md` | `docs/guides/getting-started.md` → `docs/guides/getting-started.md`; `docs/reference/cheatsheet.md` → `docs/reference/cheatsheet.md`; `docs/guides/editors.md` → `docs/guides/editors.md`; `docs/guides/install.md` → `docs/guides/install.md`; `docs/architecture/compiler.md` → `docs/architecture/compiler.md`; `docs/STATUS.md` stays |
| `AGENTS.md` | `docs/planning/PLAN-v1.md`, `docs/planning/ROADMAP.md`, `docs/planning/PLAN-self-hosting.md` → `docs/planning/...`; `docs/reference/errors/index.md`, `docs/reference/cheatsheet.md`, `docs/reference/spec/` → `docs/reference/...`; `docs/guides/editors.md`, `docs/guides/install.md` → `docs/guides/...`; `docs/operations/releasing.md` → `docs/operations/releasing.md`; `docs/adr/` and `docs/site/build.sh` stay |
| `CONTRIBUTING.md` | `docs/reference/platforms.md` → `docs/reference/platforms.md`; `docs/planning/PLAN-v1.md`, `docs/planning/PLAN-self-hosting.md` → `docs/planning/...` |
| `CHANGELOG.md` | historical links: update `docs/guides/install.md`, `docs/operations/releasing.md`, `docs/architecture/self-hosting.md`, `docs/planning/PLAN-v1.md`, `docs/planning/PLAN-self-hosting.md` to the new paths |
| `SECURITY.md` | `docs/STATUS.md` stays |

### Inbound links inside `docs/`

The link checker is the safety net. Update every relative link that points at a
moved page. The known files are:

- `docs/README.md` — rewrite against the new tree (this is the main change).
- `docs/guides/getting-started.md` — links to `cheatsheet.md`, `architecture.md`,
  `platforms.md`, `packages.md`, `editors.md`, `install.md`, `toolchain.md`,
  `windows.md`, `STATUS.md`.
- `docs/guides/install.md` — `releasing.md`, `windows.md`, `STATUS.md`.
- `docs/guides/packages.md` — `PLAN-v1.md`.
- `docs/reference/spec/06-strings-and-memory.md` — `design/memory-model.md`.
- `docs/reference/spec/07-planned.md` — `design/memory-model.md`, `PLAN-v1.md`.
- `docs/reference/spec/11-modules-tests-tools.md` — `packages.md`.
- `docs/reference/spec/13-stdlib.md` — `releasing.md`.
- `docs/reference/platforms.md` — `toolchain.md`, `windows.md`, `STATUS.md`.
- `docs/reference/windows.md` — `install.md`, `releasing.md`, `platforms.md`,
  `LLVM_DISTRIBUTION_AND_WINDOWS_DX.md`.
- `docs/reference/cheatsheet.md` — `releasing.md`.
- `docs/architecture/compiler.md` — `STATUS.md`, `PLAN-self-hosting.md`,
  `SELF_HOSTING_ROADMAP.md`, `ROADMAP.md`.
- `docs/architecture/memory/safety-audit.md` — `PLAN-v1.md`,
  `design/memory-model.md`, `memory/*`.
- `docs/architecture/memory/*.md` — links among the six memory pages.
- `docs/architecture/stdlib-boundaries.md` — `docs/database.md` (on PR #38) and
  ADR 0052 references.
- `docs/planning/PRODUCTION_READINESS.md` — `architecture.md`,
  `PLAN-production-architecture.md`, `MEMORY_SAFETY_AUDIT.md`, `platforms.md`,
  `PLAN-v1.md`.
- `docs/planning/PLAN-v1.md` — `editors.md`, `releasing.md`,
  `design/memory-model.md`, `spec/07-planned.md`, `PLAN-self-hosting.md`.
- `docs/planning/PLAN-self-hosting.md` — `STATUS.md`, `self-hosting.md`,
  `PLAN-v1.md`.
- `docs/planning/SELF_HOSTING_ROADMAP.md` — `STATUS.md`, `PLAN-self-hosting.md`,
  `self-hosting.md`, `KODE_AUDIT.md`.
- `docs/planning/PLAN-website.md` — `platforms.md`, `STATUS.md`,
  `PLAN-vscode-extension.md`.
- `docs/planning/PROPOSAL-0.4-language-decisions.md` — `STATUS.md`,
  `design/memory-model.md`, `platforms.md`, `windows.md`.
- `docs/planning/plan-fix-http-concurrency.md` — ADR 0037 link.
- `docs/adr/0024`, `0032`, `0036`, `0037`, `0038`, `0039`, `0040`, `0042`,
  `0043`, `0044`, `0045`, `0046`, `0047` — each has one or two links to
  `STATUS.md`, `PLAN-v1.md`, `self-hosting.md`, `design/memory-model.md`,
  `toolchain.md`, `windows.md`, `releasing.md`, `plan-fix-http-concurrency.md`.
  ADR numbers and filenames do not change.
- `docs/audits/repository-audit.md` — `README.md`, `STATUS.md`, `ROADMAP.md`,
  `PLAN-v1.md`, `PLAN-self-hosting.md`, `platforms.md`, `cheatsheet.md`,
  `toolchain.md`, `self-hosting.md`, `KODE_AUDIT.md` self-links.
- `docs/audits/llvm-distribution-windows.md` — `install.md`, `toolchain.md`,
  `windows.md`, `releasing.md`, `platforms.md`, `STATUS.md`.
- `docs/operations/releasing.md` — `install.md`, `windows.md`, `STATUS.md`,
  `LLVM_DISTRIBUTION_AND_WINDOWS_DX.md`.
- `docs/reference/cheatsheet.md` — delete, or point at
  `docs/reference/cheatsheet.md`.

## 4. Site and Wiki

- `docs/site/build.sh` keeps rendering `docs/reference/spec`, `docs/adr`,
  `docs/reference/cheatsheet.md`, `docs/guides/editors.md`,
  `docs/reference/platforms.md`, `docs/site/content/generics.md`,
  `docs/reference/errors/index.md`, and `CHANGELOG.md`.
- `docs/site/README.md` mentions `PLAN-website.md`; update it to
  `../planning/PLAN-website.md`.
- `docs/site/status.json` is generated by `scripts/site_status.py`. Regenerate it
  after the moves; do not hand-edit.
- Wiki source `docs/wiki/` is not on `main`. When it is present, its links use
  GitHub URLs, not relative paths, so only a full URL edit can break. Check
  `docs/wiki/26-database-postgresql.md` and the footer/sidebar after the move.
  Do not publish to the Wiki in this PR.

## 5. Validation (must all pass before opening the PR)

```sh
cargo fmt --all --check
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
./target/debug/kode fmt examples tests/run-pass --check
./scripts/selfhost.sh readiness
python3 scripts/check-links.py
./scripts/status.sh --check
python3 scripts/site_status.py --check
(cd docs/site && bash build.sh)
```

Then inspect the rendered site index and open one page from each section. A
renderer that silently drops a page is not a passing check.

## 6. Rollback and review notes

- The whole phase is one commit set on `docs/restructure-phase-1`. Revert the
  merge commit to restore the old tree.
- Review the diff with `git diff --find-renames` so a move shows as a rename, not
  a delete plus an add.
- Do not modify ADR numbers, `docs/STATUS.md` semantics, the site output, or any
  Rust behavior in this PR.
- If a link cannot be preserved, keep a one-line stub at the old path that links
  to the new page for one release, then remove it.

## 7. Known risks

| Risk | Mitigation |
| --- | --- |
| `explain.rs` include path breaks the build | Update it in the same commit as the move; `cargo build` catches it |
| `status.sh`/`site_status.py` read a missing page | Update paths before running the status check |
| Site generator drops a section | Open the built `index.html` and each section page |
| ADR links to `../PLAN-v1.md` break | Update the ADRs listed above; the link checker catches the rest |
| Changelog history gets noisy | Update only the path text; do not rewrite entries |
| Wiki links break | Wiki uses absolute GitHub URLs; check after the PR, do not publish here |


---

# Phase 2 checklist — test organization

This is the exact plan for `test/restructure-phase-2`. **Nothing here has been
executed.** The goal is one predictable location and one command per suite.

## 1. Current test surfaces (evidence)

| Surface | Location | Runner |
| --- | --- | --- |
| Language run-pass | `tests/run-pass/*.kode` + `*.out` | `crates/kode-cli/tests/conformance.rs::run_pass` |
| Language compile-fail | `tests/compile-fail/*.kode` + `*.err` | `conformance.rs::compile_fail` |
| `kode test` blocks | `tests/kode-test/*.kode` | `conformance.rs::kode_test_command` |
| Compile-pass | `tests/compile-pass/*.kode` | **no runner today** (only docs mention it) |
| Runtime / memory | `crates/kode-cli/tests/memory_safety.rs` | `cargo test -p kode-cli --test memory_safety` |
| LLVM conformance | `crates/kode-cli/tests/llvm_conformance.rs` | `cargo test -p kode-cli --test llvm_conformance` |
| HTTP client | `crates/kode-cli/tests/http_client.rs` | `cargo test -p kode-cli --test http_client` |
| HTTP router | `crates/kode-cli/tests/router_server.rs` | runs `examples/web/api.kode` |
| PostgreSQL client | `crates/kode-cli/tests/pg_client.rs` | needs `KODE_TEST_PG_URL` |
| Loose integration programs | `tests/db_postsleep.kode`, `tests/pg_pool_test.kode` | manual, not discovered |
| HTTP server fixture | `tests/http/server.kode` | manual, referenced by `docs/reference/spec/13-stdlib.md` |

## 2. Exact `git mv` list

```sh
mkdir -p tests/integration/http
git mv tests/db_postsleep.kode tests/integration/db_postsleep.kode
git mv tests/pg_pool_test.kode tests/integration/pg_pool_test.kode
git mv tests/http/server.kode tests/integration/http/server.kode
rmdir tests/http
```

Do not move `tests/run-pass/`, `tests/compile-fail/`, `tests/compile-pass/` or
`tests/kode-test/`. Their paths are part of the conformance contract.

## 3. New files

- `tests/README.md` — one table: suite, command, what it needs (service, env
  var, platform), and the approximate run time.
- `tests/std/README.md` — the rule for standard-library tests: one folder per
  module, one `.kode` file per behavior, optional `.out`, same format as
  `run-pass`. Do not create empty module folders.

## 4. Code and harness changes

| File | Change |
| --- | --- |
| `crates/kode-cli/tests/conformance.rs` | Add a `compile_pass` test that runs `kode check --strict` on every `tests/compile-pass/*.kode` and fails on any error. This closes the gap where the folder exists but nothing runs it. |
| `crates/kode-cli/tests/conformance.rs` | No path constant change: `tests_dir` already resolves `../../tests`. Integration files are not discovered, so the move does not change the harness. |
| `tests/integration/pg_pool_test.kode` | Update the header command to the new path. |
| `docs/reference/spec/13-stdlib.md` | `kode run tests/http/server.kode -- 8080` → `kode run tests/integration/http/server.kode -- 8080`. |
| `docs/architecture/testing.md` | Replace the flat table with the same table as `tests/README.md`; point `compile-pass` at the new `conformance.rs` test. |
| `crates/kode-cli/tests/pg_client.rs` | No path change: it writes a temporary `.kode` file. Confirm after the move. |
| `crates/kode-cli/tests/http_client.rs` | No path change: it writes a temporary `.kode` file. Confirm after the move. |
| `crates/kode-cli/tests/router_server.rs` | No path change: it runs `examples/web/api.kode`. Confirm after the move. |

## 5. Scripts and CI

| File | Change |
| --- | --- |
| `scripts/status.sh` | No change. It counts `tests/run-pass` and `tests/compile-fail` only. Do not add integration programs to the Kode line count. |
| `scripts/selfhost.sh` | No change. `CORPUS` is `tests/run-pass tests/compile-fail examples benchmarks selfhost/spec`. |
| `.github/workflows/ci.yml` | No path change. `cargo test --workspace` picks up the new `compile_pass` test. The `kode fmt tests/run-pass examples --check` line stays. |
| `.github/workflows/ci.yml` | Optional: add `cargo test -p kode-cli --test conformance compile_pass` as a named step only if the job log needs clarity. The workspace run already covers it. |
| `benchmarks/leaks/run.sh` | Comment says the leak programs must not live in `tests/run-pass`. No change. |

## 6. Documentation links after the move

- `docs/reference/spec/13-stdlib.md` — the `tests/http/server.kode` example path.
- `docs/architecture/testing.md` — all example paths.
- `docs/architecture/self-hosting.md` — counts stay; paths `tests/run-pass` and
  `tests/compile-fail` do not move.
- `docs/audits/repository-audit.md` — historical paths; do not rewrite the dated snapshot.
- `docs/audits/repository-audit.md` after Phase 1 — historical snapshot; leave it.

## 7. Validation (must all pass before opening the PR)

```sh
cargo fmt --all --check
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p kode-cli --test conformance
cargo test -p kode-cli --test memory_safety
./target/debug/kode fmt tests/run-pass examples --check
./scripts/selfhost.sh readiness
python3 scripts/check-links.py
./scripts/status.sh --check
python3 scripts/site_status.py --check
```

Then run one integration file by hand to prove the new path works:

```sh
KODE_TEST_PG_URL='postgres://bench:bench@127.0.0.1:55432/kode_bench?sslmode=disable' \
  ./target/debug/kode run tests/integration/pg_pool_test.kode
./target/debug/kode run tests/integration/http/server.kode -- 8080
```

A skipped or deleted integration test is a failure, not a pass.

## 8. Risks

| Risk | Mitigation |
| --- | --- |
| The new `compile_pass` test exposes a file that does not compile | Fix the file or the compiler; do not delete the test |
| A doc still points at `tests/http/server.kode` | `scripts/check-links.py` does not check code spans; grep for the old path before opening the PR |
| Integration files are picked up by a future glob | Keep the harness explicit: only `run-pass`, `compile-fail`, `compile-pass`, `kode-test` are discovered |
| CI time grows | The new test is small; keep the 40-minute job timeout |
