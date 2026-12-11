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
| 2 | Test organization | `test/restructure-phase-2` | — | Blocked on phase 1 |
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
git mv docs/getting-started.md docs/guides/getting-started.md
git mv docs/install.md docs/guides/install.md
git mv docs/packages.md docs/guides/packages.md
git mv docs/editors.md docs/guides/editors.md
git mv docs/toolchain.md docs/guides/toolchain.md
git mv docs/documentation-conventions.md docs/guides/documentation-conventions.md
```

### Reference

```sh
git mv docs/spec docs/reference/spec
git mv docs/errors docs/reference/errors
git mv docs/cheatsheet.md docs/reference/cheatsheet.md
git mv docs/platforms.md docs/reference/platforms.md
git mv docs/windows.md docs/reference/windows.md
```

### Architecture

```sh
git mv docs/architecture.md docs/architecture/compiler.md
git mv docs/design/mir.md docs/architecture/mir.md
git mv docs/design/errors.md docs/architecture/diagnostics.md
git mv docs/design/memory-model.md docs/architecture/memory-model.md
git mv docs/design/testing.md docs/architecture/testing.md
git mv docs/self-hosting.md docs/architecture/self-hosting.md
git mv docs/stdlib-architecture.md docs/architecture/stdlib-boundaries.md
git mv docs/MEMORY_SAFETY_AUDIT.md docs/architecture/memory/safety-audit.md
git mv docs/memory/current-memory-architecture.md docs/architecture/memory/current.md
git mv docs/memory/memory-performance-baseline.md docs/architecture/memory/performance-baseline.md
git mv docs/memory/memory-regression-history.md docs/architecture/memory/regression-history.md
git mv docs/memory/memory-safety-findings.md docs/architecture/memory/findings.md
git mv docs/memory/memory-test-suite.md docs/architecture/memory/test-suite.md
git mv docs/memory/memory-sanitizers.md docs/architecture/memory/sanitizers.md
```

`docs/design/architecture.md` is consolidated into `docs/architecture/compiler.md`
and then removed. Its diagram is short and already present in the compiler page.
Do not keep two architecture pages.

```sh
git rm docs/design/architecture.md
```

`docs/design/` and `docs/memory/` disappear after these moves.

### Audits

```sh
git mv docs/KODE_AUDIT.md docs/audits/repository-audit.md
git mv docs/LLVM_DISTRIBUTION_AND_WINDOWS_DX.md docs/audits/llvm-distribution-windows.md
```

`docs/a.md` is untracked. Do not commit it. Delete it locally or move it to
`docs/audits/` with a date and a "snapshot, not current documentation" header.

### Planning

```sh
git mv docs/ROADMAP.md docs/planning/ROADMAP.md
git mv docs/PLAN-v1.md docs/planning/PLAN-v1.md
git mv docs/PLAN-self-hosting.md docs/planning/PLAN-self-hosting.md
git mv docs/SELF_HOSTING_ROADMAP.md docs/planning/SELF_HOSTING_ROADMAP.md
git mv docs/PLAN-production-architecture.md docs/planning/PLAN-production-architecture.md
git mv docs/PRODUCTION_READINESS.md docs/planning/PRODUCTION_READINESS.md
git mv docs/PLAN-vscode-extension.md docs/planning/PLAN-vscode-extension.md
git mv docs/PLAN-website.md docs/planning/PLAN-website.md
git mv docs/PROPOSAL-0.4-language-decisions.md docs/planning/PROPOSAL-0.4-language-decisions.md
git mv docs/plan-fix-http-concurrency.md docs/planning/plan-fix-http-concurrency.md
git mv docs/REPOSITORY_RESTRUCTURE.md docs/planning/restructure.md
```

### Operations

```sh
git mv docs/releasing.md docs/operations/releasing.md
```

### What does not move

- `docs/README.md` — stays and becomes the map.
- `docs/STATUS.md` — stays. Scripts and the site read this exact path.
- `docs/adr/` — stays. Numbers and filenames never change.
- `docs/site/` — stays. The generator and `status.json` stay in place.
- `docs/assets/` — stays.
- `docs/agents/cheatsheet.md` — delete or fold into `docs/reference/cheatsheet.md`.
  It is 9 lines and duplicates the link. Do not keep a second cheat sheet.

## 3. Exact reference updates

Update these in the same PR as the moves. Line numbers drift, so match the
string, not the line.

### Code and build (a missed path breaks the build or a test)

| File | Change |
| --- | --- |
| `crates/kode-cli/src/explain.rs` | `include_str!` path `../../../docs/errors/index.md` → `../../../docs/reference/errors/index.md` |
| `crates/kode-cli/tests/explain_codes.rs` | `root().join("docs/errors/index.md")` → `docs/reference/errors/index.md` |
| `crates/kode-sema/src/check/item.rs` | help text `docs/ROADMAP.md` → `docs/planning/ROADMAP.md` |
| `crates/kode-rt/Cargo.toml` | comment `docs/LLVM_DISTRIBUTION_AND_WINDOWS_DX.md` → `docs/audits/llvm-distribution-windows.md` |
| `crates/kode-llvm/B7.md` | `docs/PLAN-v1.md` → `docs/planning/PLAN-v1.md` |
| `crates/kode-llvm/B9.md` | `docs/platforms.md` → `docs/reference/platforms.md` |
| `install.sh` | `docs/install.md` → `docs/guides/install.md` |

### Scripts (a missed path breaks CI or the site)

| File | Change |
| --- | --- |
| `scripts/status.sh` | `docs/spec` → `docs/reference/spec`; `docs/errors/index.md` → `docs/reference/errors/index.md`; `docs/adr` and `docs/STATUS.md` stay |
| `scripts/site_status.py` | `docs/platforms.md` → `docs/reference/platforms.md`; `docs/errors/index.md` → `docs/reference/errors/index.md`; update the `source_of_truth` strings and the `"platforms"` value |
| `scripts/selfhost.sh` | every `docs/PLAN-self-hosting.md` → `docs/planning/PLAN-self-hosting.md` (6 sites) |
| `docs/site/build.sh` | `docs/spec/*.md` → `docs/reference/spec/*.md`; `docs/cheatsheet.md` → `docs/reference/cheatsheet.md`; `docs/editors.md` → `docs/guides/editors.md`; `docs/platforms.md` → `docs/reference/platforms.md`; `docs/errors/index.md` → `docs/reference/errors/index.md`; `docs/adr/*.md` stays |
| `benchmarks/http/tls.md` | `docs/PLAN-v1.md` → `docs/planning/PLAN-v1.md` |
| `benchmarks/leaks/nocycle.kode` | `docs/design/memory-model.md` → `docs/architecture/memory-model.md` |

### CI and contribution templates

| File | Change |
| --- | --- |
| `.github/workflows/ci.yml` | comment `docs/PLAN-self-hosting.md` → `docs/planning/PLAN-self-hosting.md`; comment `docs/platforms.md` → `docs/reference/platforms.md`; `docs/STATUS.md` and `docs/site/status.json` stay |
| `.github/workflows/release.yml` | comment `docs/releasing.md` → `docs/operations/releasing.md` |
| `.github/PULL_REQUEST_TEMPLATE.md` | `docs/spec/` → `docs/reference/spec/` |
| `.github/ISSUE_TEMPLATE/feature-request.md` | `docs/adr/` stays |

### Root Markdown

| File | Change |
| --- | --- |
| `README.md` | `docs/getting-started.md` → `docs/guides/getting-started.md`; `docs/cheatsheet.md` → `docs/reference/cheatsheet.md`; `docs/editors.md` → `docs/guides/editors.md`; `docs/install.md` → `docs/guides/install.md`; `docs/architecture.md` → `docs/architecture/compiler.md`; `docs/STATUS.md` stays |
| `AGENTS.md` | `docs/PLAN-v1.md`, `docs/ROADMAP.md`, `docs/PLAN-self-hosting.md` → `docs/planning/...`; `docs/errors/index.md`, `docs/cheatsheet.md`, `docs/spec/` → `docs/reference/...`; `docs/editors.md`, `docs/install.md` → `docs/guides/...`; `docs/releasing.md` → `docs/operations/releasing.md`; `docs/adr/` and `docs/site/build.sh` stay |
| `CONTRIBUTING.md` | `docs/platforms.md` → `docs/reference/platforms.md`; `docs/PLAN-v1.md`, `docs/PLAN-self-hosting.md` → `docs/planning/...` |
| `CHANGELOG.md` | historical links: update `docs/install.md`, `docs/releasing.md`, `docs/self-hosting.md`, `docs/PLAN-v1.md`, `docs/PLAN-self-hosting.md` to the new paths |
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
- `docs/agents/cheatsheet.md` — delete, or point at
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
