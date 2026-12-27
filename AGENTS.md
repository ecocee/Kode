# Instructions for AI agents working on Kode

Kode is a statically typed language compiled to small native binaries. The compiler is written in Rust and emits textual LLVM IR (Cranelift was removed; `--backend=cranelift` is refused). Memory is reference counted. Each program is one self-contained binary with only the runtime functions it uses. Read `README.md`, then `docs/planning/PLAN-v1.md` (the current plan), before changing anything.

The maintainer works under 10 hours a week alone. Keep every change small, tested and reviewable.

## Commands

```
cargo build --workspace          # build compiler and runtime (needed before running tests)
cargo test --workspace           # conformance suite (sets KODE_LEAK_CHECK=1)
cargo clippy --workspace         # lints must stay clean
./target/debug/kode fmt --check <paths>
./target/debug/kode check file.kode --format=json   # structured errors
./target/debug/kode mir file.kode                    # see what the compiler produced
./target/debug/kode doctor                           # toolchain and package state
benchmarks/run.sh                                    # wall clock and peak RSS, writes benchmarks/report.md
```

## Where things live

Paths below were true when this file was last checked. If one is wrong, fix this file in the same change.

| To change... | Edit |
|---|---|
| tokens, keywords, string escapes | `crates/kode-syntax/src/token.rs`, `lexer.rs` |
| syntax tree | `crates/kode-syntax/src/ast/` |
| grammar | `crates/kode-syntax/src/parser/` (expr, stmt, item) |
| type rules, error messages | `crates/kode-sema/src/check/` |
| built-in and standard-library functions | `kode-sema/src/std_fns.rs` (one row per function; older code used `builtins.rs`), `kode-mir/src/lower/expr.rs`, `crates/kode-llvm/src/lower.rs` (the `RT` table), `kode-rt/src/` |
| memory management (retain/release) | `crates/kode-mir/src/lower/mod.rs` (rules), `expr.rs`, `data.rs`, `stmt.rs` |
| lists, maps, classes, optionals, errors in MIR | `crates/kode-mir/src/lower/data.rs` |
| generics and monomorphization | see ADR 0030, then `kode-sema` and `kode-mir` |
| closures, channels, tasks | ADRs 0026, 0028; `kode-mir`, `kode-rt` |
| `kode test` runner | `crates/kode-mir/src/lower/tests.rs`, `crates/kode-cli/src/main.rs` |
| imports, packages, `kode.toml`, `kode.lock` | `crates/kode-cli/src/driver.rs`, `source.rs` |
| `kode fmt`, `kode explain` | `crates/kode-cli/src/fmt.rs`, `explain.rs` (reads `docs/reference/errors/index.md`) |
| `kode tokens` / `kode ast` dumps (the self-hosting oracles) | `crates/kode-syntax/src/dump.rs`, `dump/ast.rs` |
| the bootstrap harness | `scripts/selfhost.sh` (plan: `docs/planning/PLAN-self-hosting.md`) |
| the self-hosted compiler (S1 lexer) | `selfhost/` — `tokens.kode`, `keywords.kode`, `bytes.kode`, `strings.kode`, `lexer.kode`, `dump.kode`, `main.kode`; cases in `selfhost/spec/`; parity via `./scripts/selfhost.sh stage1` |
| the port's MIR lowering (S4) | `selfhost/lower_core.kode` (the builder), `lower_stmt.kode`, `lower_expr.kode`, `ops.kode`, `lower.kode` (functions, classes, `main`), `classes.kode` (the class table: offsets, defaults, method shapes), `consts.kode` (the const table, inlined at use), `pieces.kode` (interpolation, holes, literals, call arguments), `lists.kode` (list element kinds and the line an index passes); the dump is `mir.kode`, the interpreter `eval.kode` with the values and shadow counts in `own.kode`; the module graph it lowers is `modules.kode` (`Loaded.order` is the oracle's post-order); multi-file cases in `selfhost/spec/modules/`; gates via `./scripts/selfhost.sh mir\|run\|modules\|own\|report\|corpus`; `selfhost/spec/own/` is the ownership stress set |
| language server | `kode lsp` in `kode-cli`; editor setup in `docs/guides/editors.md` |
| `kode doc` and the docs site | `docs/site/build.sh` |
| PostgreSQL client | `crates/kode-rt/src/pg/client.rs` (API, handles, JSON results), `pg/pg_wire.rs` (protocol, SCRAM), `text/sha256.rs` + `text/base64.rs` (SCRAM hashing) |
| LLVM IR and machine code | `crates/kode-llvm/src/lower.rs`, `clang.rs` |
| linking objects with the runtime | `crates/kode-link/src/link.rs` |
| runtime functions | `crates/kode-rt/src/` (object, string, list, map, error, io, and others); register new ones in `kode-mir/src/ir.rs` (`RtFn`) and `crates/kode-llvm/src/lower.rs` (`RT`) |
| benchmarks and measurements | `benchmarks/`, `benchmarks/report.md` |
| third-party notices in a release | `scripts/third-party-notices.py` (the generator), `THIRD-PARTY-NOTICES.md` (generated — regenerate, never hand-edit; CI checks it) |
| the one-line installers | `install.sh` (macOS/Linux), `install.ps1` (Windows); they consume the release layout in `.github/workflows/release.yml` — `docs/guides/install.md` and `docs/operations/releasing.md` describe the same contract, change them together |
| licensing, trademark and community docs | `LICENSE` (unmodified Apache-2.0 — do not fill in the appendix), `TRADEMARKS.md`, `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md` |

## Rules

1. **Tests first.** A new feature starts as a `.kode` file with a `.out` file in `tests/run-pass/`, or a `.kode` file with an `.err` file (the error code) in `tests/compile-fail/`. A run-pass program that writes to stderr adds a `name.err` with the expected text: `llvm_conformance` compares it exactly, and programs without one must keep stderr empty.
2. **Every error has a stable code** (`E0xxx`, warnings `W0xxx`) and a hint. Add new codes to `docs/reference/errors/index.md`, and make sure `kode explain` works for them.
3. **Do not change language behavior without an ADR** in `docs/adr/` (context, decision, alternatives, consequences).
4. **Only MIR reaches the backend.** Do not read the AST in `kode-llvm`.
5. **Strings and objects are reference counted.** Follow the ownership rules at the top of `crates/kode-mir/src/lower/mod.rs`. `cargo test` must still report no leaks. Never loosen, skip or delete a leak check or a failing test to get green.
6. Keep files under about 500 lines; split by idea.
7. **Docs never lag the compiler.** When behavior changes, update in the same change: `README.md`, `CHANGELOG.md`, `docs/planning/ROADMAP.md`, `docs/planning/PLAN-v1.md`, `docs/reference/cheatsheet.md` and the relevant `docs/reference/spec/` chapter.
8. **No claim without a measurement.** Performance, memory and binary-size claims need before/after numbers in `benchmarks/report.md`. Do not merge an optimization without them.
9. **Keep compatibility.** `--format=json` diagnostics stay backward compatible, and `kode fmt` output stays stable unless an ADR says otherwise.
10. **Stay in scope.** Make the smallest change that passes the tests. No refactors outside the task.
11. **Prefer `.kode`, then C, then Rust.** Write new compiler/port, stdlib, and tooling code in `.kode` (`selfhost/`, `std/`) first. If `.kode` cannot express a low-level runtime or OS boundary, use C. Only write or modify Rust when neither `.kode` nor C can do the job.

## Workflow

- One branch per plan item, named by intent (`feat/<item>`, `fix/<item>`,
  `docs/<topic>`, `perf/<subject>`, `refactor/<area>`, `test/<coverage>`,
  `release/<version>`), with its tests, ADR and docs in the same commit set, so
  `git log` reads like the plan. Never commit to `main`.
- Every commit needs a `Signed-off-by` line: `git commit -s` on new commits, `git commit --amend -s --no-edit` or `git rebase --signoff <base>` on ones already made. No workflow enforces it yet, so a missing line is a review finding, not a green check.
- Write a short plan (files, tests, risks) before starting an item and wait for approval at each gate in the plan.
- If a failure is still unresolved after two attempts, stop and report what you found.
- After each item, report: what changed, tests and ADRs added, measurements, risks, and the next item.

## Pre-PR and issue checklist

Run these **after your final code and formatting edits** so CI passes on the first push:

1. **Format first, status scripts last:** Run `cargo fmt --all` and `./target/debug/kode fmt <changed .kode>` *before* `./scripts/status.sh` and `python3 scripts/site_status.py`. Never edit Rust/Kode files after generating `docs/STATUS.md` and `docs/site/status.json` without re-running them.
2. **Verify exact `.out` bytes:** Run both `KODE_LEAK_CHECK=1 cargo test -p kode-cli --test llvm_conformance` and `cargo test -p kode-cli --test conformance -- run_pass`. `llvm_conformance` trims trailing whitespace, while `conformance` (and the Linux sanitizer jobs) compares `.out` files byte-for-byte.
3. **Selfhost parity & ledger hygiene:** When adding diagnostics, type rules, or `tests/run-pass`/`tests/compile-fail` cases, update `selfhost/` parity (e.g. `selfhost/containers.kode`) and test with `kode run selfhost/main.kode -- check <file>`. If running `./scripts/selfhost.sh ledger`, rebuild `stage1` first and inspect `git diff selfhost/spec/corpus-out-of-scope.txt` so unrelated entries from `main` are never dropped.
4. **Final lint & link gates:** Run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `python3 scripts/check-links.py` before committing.
5. **PR & issue quality:** Include concrete scope, exact file paths, and acceptance criteria when creating issues. For PRs, sync with `origin/main`, sign every commit (`git commit -s`), pass `<pr-number>` when using `gh pr merge <pr> --repo ecocee/Kode --squash --auto --delete-branch`, and add `--label full-ci` when code or tests change.

## Git policy

This repository develops through pull requests. `main` is protected; the rules
below hold for every agent and every human, including the maintainer.

Never:

- commit directly to `main`;
- push directly to `main`;
- force-push a shared branch (`main`, or any branch you did not
  create in this session);
- bypass branch protection or admin enforcement;
- approve your own pull request;
- merge a pull request with failing or incomplete required checks;
- publish a release, upload an installer or tag a version without explicit
  approval;
- discard working-tree changes you did not make (`git checkout .`, `git reset
  --hard`, `git clean`), or rewrite commits that are already pushed.

Always:

- start from the latest `origin/main`: `git fetch origin && git switch main &&
  git pull --ff-only origin main`;
- work on a branch named by intent (`feat/`, `fix/`, `docs/`, `perf/`,
  `refactor/`, `test/`, `release/`);
- run the checks the change needs and read `git diff` before requesting review;
- push the branch and open a pull request against `main` with `gh pr create`;
- sign every commit (`git commit -s`), so the pull request passes the DCO check.

A task is complete when its dedicated branch is pushed and its pull request is
open, or merged to `main` once all required CI checks pass (when requested by
the maintainer). Never force-merge or bypass branch protection.

If a protection rule blocks an operation, stop and report it. Do not look for a
way around it, and do not ask for a token that would allow it.

## Ask the maintainer first (do not decide alone)

- Third-party crates in the runtime (TLS, database, regex, crypto). Never hand-write crypto. Show the binary-size impact against the budget (under 1 MB stripped for a typical server).
- Any change to the memory model, the binary model or the backend.
- Any new syntax or breaking change to existing behavior.
- A performance budget that cannot be met.

## Non-goals for v1.0

A JIT, a shared `.so` runtime, a package-manager-installed VM, and the skipped M8 features (memory budgets, `uses` effects, typed `ask`/`tool`).