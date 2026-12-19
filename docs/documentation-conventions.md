# Documentation conventions

These rules keep the docs consistent as the repository grows. They follow
ADR 0053.

## Where a page belongs

| Section | Use it for | Entry point |
| --- | --- | --- |
| `docs/guides/` | tasks: install, packages, editors, toolchain | `docs/guides/README.md` |
| `docs/reference/` | the language spec, error codes, cheat sheet, platforms | `docs/reference/README.md` |
| `docs/architecture/` | compiler, runtime, memory model, subsystem READMEs | `docs/architecture/README.md` |
| `docs/adr/` | one decision per file, numbered forever | `docs/adr/README.md` |
| `docs/audits/` | dated snapshots, not current documentation | `docs/audits/README.md` |
| `docs/planning/` | roadmaps and plans | `docs/planning/README.md` |
| `docs/operations/` | releasing, CI, sanitizers, status generation | `docs/operations/README.md` |
| `docs/` (top level) | project entry pages: architecture, install, development, testing, release, versioning | `docs/README.md` |

A new page is linked from its section README and from `docs/README.md` when it
is a major entry point. Orphan pages are a review finding.

## Writing

- Short sentences. Active voice. One idea per paragraph.
- Say what the code does today. Label proposed work as proposed.
- Use a stable error code when you name an error (`E0301`), not a guess.
- Prefer a link to the code or a test over a copy of it.
- A page about a measurement states the date and the command.

## Files and names

- Lowercase, hyphenated names: `memory-safety-audit.md`, not `MemoryAudit.md`.
- ADRs keep their number and filename: `NNNN-short-title.md`.
- A page that is replaced keeps a stub with a link to the replacement.
- Do not create a second page for the same topic. Extend the existing one.

## Links

- Use relative links inside `docs/`. They work on GitHub and on the site.
- Use full repository URLs only for links outside `docs/`.
- `scripts/check-links.py` checks every relative link in tracked Markdown.
  CI runs it on every pull request. A broken link fails the job.

## Code samples

- A sample must run with the current compiler. If it cannot run, mark it
  "proposed" and explain what is missing.
- Show the command that runs the sample when it is not obvious.

## Audits

An audit is a dated snapshot. Start it with the date and this sentence: "This is
a snapshot, not current documentation." Link to the current page that supersedes
it when one exists.
