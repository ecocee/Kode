# ADR 0053: Documentation hierarchy and conventions

Status: **accepted** for the repository restructure.

## Context

`docs/` holds 100+ Markdown files. Guides, language reference, architecture,
audits, plans and status pages are mixed at one level. Two architecture pages
exist (`docs/architecture/compiler.md` and `docs/architecture/compiler.md`), memory-safety
material is split across `docs/architecture/memory/safety-audit.md` and `docs/architecture/memory/`, and
`docs/reference/spec/11-modules-tests-tools.md` is a placeholder. A new contributor must
read `docs/README.md` and then guess where a page belongs.

## Decision

1. Use six top-level sections under `docs/`. Each section has one entry point:
   - `docs/guides/` — task-oriented pages (install, packages, editors, toolchain).
   - `docs/reference/` — the language spec, error codes, cheat sheet, platforms.
   - `docs/architecture/` — the compiler and runtime design, the memory model,
     and the subsystem READMEs.
   - `docs/adr/` — one record per decision. Numbers never change.
   - `docs/audits/` — dated measurement snapshots. Each page states its date and
     that it is not current documentation.
   - `docs/planning/` — roadmaps and plans. Planning pages link to `STATUS.md`
     and do not repeat its facts.
   - `docs/operations/` — releasing, CI, sanitizers, status generation.
2. `docs/README.md` is the single navigation entry point. Every page in `docs/`
   is linked from it, directly or through a section README.
3. One source of truth for status: `docs/STATUS.md`. Plans must not restate its
   measured numbers.
4. A page that is superseded keeps a short stub that links to its replacement.
   Delete only content that is wrong and has no historical value.
5. Links are relative and checked by `scripts/check-links.py` in CI.
6. The documentation site renders from `docs/`; it must not be a second copy.

## Consequences

- Moving a page is a `git mv` plus a link fix. ADR numbers and filenames stay.
- Audits are explicitly dated, so a reader cannot mistake them for current docs.
- The site generator and the status scripts need path updates in the same PR as
  a move.

## Alternatives considered

- Flat `docs/` with a bigger index: rejected; the index becomes the bottleneck.
- A separate docs repository: rejected for now; it splits changes from the code.
