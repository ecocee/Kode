# Repository restructure

This page tracks the six-phase restructure. Each phase has one branch and one
pull request. A phase starts only after the previous phase merges, because a
later phase moves files that an earlier phase created.

Status: **Phase 0 in review.** Phases 1–5 wait for the merge of the phase before
them.

| Phase | Scope | Branch | PR | Status |
| --- | --- | --- | --- | --- |
| 0 | Decisions, spec 11, link check, boundaries | `docs/restructure-phase-0` | [#41](https://github.com/ecocee/Kode/pull/41) | In review |
| 1 | Documentation hierarchy | `docs/restructure-phase-1` | — | Blocked on phase 0 |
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
