# Plan: keeping kode.ecocee.in consistent with the compiler

Status: **investigation done, generator landed, site change not started.**

## What is deployed today

`kode.ecocee.in` is a static site that presents the language and carries a
documentation guide under `/kode/guide/`. On the pages fetched for this
investigation it states: v0.3.11, runtime ABI 0006, Apache-2.0, "Windows x86-64
builds are available in preview". Those four match `docs/STATUS.md` and
`docs/reference/platforms.md` today.

**Its source is not in this repository.** There is no Pages workflow in
`.github/workflows/`, no CNAME, no site sources under `docs/`, and nothing in the
tree that builds those pages.

`docs/site/build.sh` is a different thing: it renders the spec, the ADRs and the
guides into `docs/site/out/` with AWK for local reading. It is git-ignored, is
not run by CI, and does not produce anything that is deployed.

So the site is maintained independently, with its version and feature copy
retyped by hand at each release. Which repository deploys it, and from which
branch, needs the account owner to answer; it cannot be determined from this
workspace.

## What drifts, and how it has already

- **Version.** The site carries `v0.3.11` in a header, a footer and the guide
  title. Every release has to find all of them.
- **Feature wording.** The guide's sidebar has a chapter called "Structs &
  Enums". The language has classes and enums; it has no structs, and ADR 0006
  says so.
- **Who needs what.** The home page says "Needs Rust 1.91+ and a C compiler".
  Rust is needed to build the compiler; someone running Kode binaries needs
  `clang` and a linker, not Rust. The install page has the same risk.
- **Measurements.** The home page repeats five rows of `benchmarks/report.md`
  (fib, loop_mod, mandel, collatz, sieve) with a Python 3.14 column, copied by
  hand. The report now records the commit and the Python version it used, so
  the site's copy and the report will disagree after any re-measurement, and
  nothing on either side notices.
- **The extension listing.** The Marketplace's `ECOCEE.kode` description is
  older still and advertises macros, `async` and `::` paths. See
  [PLAN-vscode-extension.md](PLAN-vscode-extension.md); it is the same class of
  defect, one repository further away.

## The smallest integration that fixes it

The repository now publishes one machine-readable snapshot:
`docs/site/status.json`, written by `scripts/site_status.py` from
`docs/STATUS.md` and `docs/reference/platforms.md`, with `--check` in CI so it cannot go
stale. It carries the version, the measured baseline, each implemented area with
its evidence, the deliberate limits, and the platform matrix with the support
level of each.

A site build then needs two changes, both in its own repository:

1. **Read the snapshot at build time**, from the raw URL of the file on `main`:
   `https://raw.githubusercontent.com/ecocee/Kode/main/docs/site/status.json`.
   Render the version, the platform badges and the feature list from it, and
   fail the build if the fetch fails rather than falling back to prose.
2. **Gate the feature claims.** Any sentence that says a construct works must
   come from an entry in `implemented`, or be dropped. Constructs named in
   `limits` (wrapping arithmetic, `weak`, fixed-width integers, C FFI, debug
   info, a package registry) must not appear as features anywhere on the site.

For the benchmark table, the same rule: read `benchmarks/report.md`'s numbers
from CI's job summary or from a JSON export like the snapshot, or link to the
report instead of copying it.

## Why the repository side stops here

Publishing the snapshot is safe and useful on its own: it is generated, checked
in CI, and documented. Rewriting the site is not, for two reasons: its source is
not here, and a deployment of it cannot be verified from this workspace (no
credentials, and deploying is not part of this work). Whoever maintains it needs
to make the two changes above in that repository.

## Ordering, once the site repository is known

1. Add the snapshot fetch and the version/platform rendering; check the pages
   against today's numbers.
2. Replace the copied benchmark table with a link or a build-time fetch.
3. Remove "Structs" from the guide's title and fix the Rust requirement line.
4. Add a check to that repository's CI: fail when `status.json` names a version
   that is not the latest release tag, so a forgotten redeploy is visible.
