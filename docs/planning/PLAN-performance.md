# Plan: beat C++ on the reference benchmarks

This plan is a proposal. It changes no compiler behavior until the maintainer
approves each phase and the tests and measurements in that phase pass.

## Goal

Make Kode faster than C++ on the 16-workload reference suite at medium and
large sizes, measured on one machine with checksum-checked programs.

Two gates:

1. **Gate 1:** Kode median wall time beats the idiomatic C++ row on every
   supported workload at medium and large size.
2. **Gate 2:** Kode beats the fastest C++ row on at least 12 of 16 workloads
   and reports every loss.

No speed claim goes into `README.md` or `benchmarks/report.md` until the same
machine and run produce the before/after numbers. A loss is reported as a loss.

## Baseline

The local small-size run in the reference suite (PR #123, 2026-12-23, Apple M5,
Apple clang 21.0.0, Kode 0.3.16) timed 47 rows. Kode was slower than both C++
and Rust on every supported row. Examples (median whole-process ms):

| Workload | Kode | C++ | Rust | Main cost |
|---|---:|---:|---:|---|
| `sum` | 12.50 | 5.65 | 5.80 | startup and loop overhead |
| `push` | 36.32 | 6.25 | 5.45 | allocation and growth |
| `strlist` | 70.65 | 11.83 | 14.97 | string storage and copies |
| `records` | 75.29 | 24.64 | 18.81 | per-record allocation |
| `sexp` | 299.33 | 83.96 | 73.15 | tree allocation and layout |
| `blur` | 39.23 | 26.25 | 7.06 | flat indexing and checks |
| `particles` | skipped | 17.72 | 15.73 | Kode has no `f32` |

Only small sizes were run locally. Medium and large sizes, memory, binary size
and compile time are not yet a baseline.

## Non-goals

- Do not copy another language's syntax, memory model, file extension or
  benchmark files. Kode implementations stay `.kode`; reference rows stay
  `.cpp` and `.rs`.
- Do not replace the reference-counted heap with data stacks or a tracing GC.
  That is a different language model and would break classes, closures,
  channels, packages and the ABI. Any memory-model change needs its own ADR and
  maintainer approval.
- Do not add benchmark-only shortcuts, change benchmark inputs, skip leak
  checks, or weaken correctness tests.
- Do not claim a win from a different algorithm or representation. Where
  representations differ, say so in the report.

## Phases

### Phase 0 — baseline and harness

Files: `benchmarks/reference/run.py`, `benchmarks/reference/README.md`,
`benchmarks/reference/results/`, `benchmarks/report.md`.

Work:

- Merge or rebase the reference suite, then run small, medium and large sizes on
  one machine with at least 5 repetitions.
- Record median, min, max, standard deviation, peak RSS, binary size and compile
  time for Kode, C++ and Rust.
- Record host, compiler versions, flags and a startup-only floor.
- Add a report table with Kode/C++ and Kode/Rust ratios per workload and size.

Tests: checksum gate passes for every timed row; skipped rows stay listed.
Gate: baseline is reproducible and the maintainer accepts the target list.
Risks: long run times and machine noise; use one machine and report raw JSON.

### Phase 1 — low-risk compiler and runtime wins

One PR per item. Run the focused tests and the reference suite before and after.

1. **Bounds-check elimination and range facts.**
   - Files: `crates/kode-mir/src/opt.rs`, `crates/kode-llvm/src/lower.rs`,
     `crates/kode-mir/src/ir.rs`, `crates/kode-cli/tests/`.
   - Idea: prove index ranges from loops, lengths and comparisons, then remove
     checks only when the proof is local and safe. Add a debug flag or report
     that shows remaining checks.
   - Tests: run-pass and trap tests for every edge case; differential output
     between optimized and `--opt=none`; fuzz/sanitizer smoke.
   - Gate: fewer checks on `blur`, `sum`, `tree` and `calc` with no missed trap.
2. **Reference-count traffic in hot loops.**
   - Files: `crates/kode-mir/src/opt.rs`, `crates/kode-mir/src/lower/`,
     `crates/kode-rt/src/core/object.rs`, `crates/kode-cli/tests/memory_safety.rs`.
   - Idea: extend the existing retain/release elimination to more straight-line
     and loop cases, and avoid takes/releases around borrowed runtime calls.
     Do not change atomic semantics without a memory-model ADR.
   - Tests: full leak check, concurrency tests, no double free under stress.
   - Gate: retain/release count drops on allocation-heavy rows; RSS does not
     grow.
3. **Startup and teardown cost.**
   - Files: `crates/kode-rt/src/core/`, `crates/kode-llvm/src/lower.rs`,
     `crates/kode-link/src/link.rs`.
   - Idea: measure the empty-program floor, remove unnecessary runtime setup,
     and link only used runtime parts. Keep the single-binary rule.
   - Gate: startup floor is lower and no test changes.
4. **String and list operation copies.**
   - Files: `crates/kode-rt/src/text/`, `crates/kode-rt/src/collections/`,
     `crates/kode-mir/src/lower/data.rs`, `crates/kode-sema/src/std_fns.rs`.
   - Idea: find extra copies in concatenation, slicing, `push` growth and
     sorting; keep API behavior and leak rules identical.
   - Gate: fewer allocations and copies on `strlist`, `push`, `words`;
     leak checks pass.

### Phase 2 — compact representation (needs ADRs)

These change language types or layout, so they need ADRs and maintainer
approval before code.

1. **Fixed-width integers and `f32`** (#113). Add `u8/i8/u16/i16/u32/i32/u64/i64`
   and `f32` with checked overflow rules consistent with ADR 0009. Unlocks
   `particles` parity and smaller data. Files: `kode-syntax`, `kode-sema`,
   `kode-mir`, `kode-llvm`, `kode-rt`, spec and tests.
2. **Compact value and enum layout.** Store payload enums at the variant size
   where the type is immutable, pack small fields, and avoid pointer and
   header overhead where ownership is static. Start with a design note and a
   prototype for one workload.
3. **Inline small strings and short lists.** Avoid heap allocation for short
   values where the type makes that safe. Keep reference stability and RC rules
   explicit.
4. **Slices and views without copies.** If the language keeps ownership rules,
   define read-only slice types that do not allocate, then use them in string
   and record benchmarks. This is a language change and needs an ADR.

### Phase 3 — data structure and runtime tuning

Files: `crates/kode-rt/src/collections/list.rs`, `map.rs`,
`crates/kode-rt/src/text/`, `crates/kode-rt/src/net/`.

- Measure list growth policy, map hashing and probing, sorting, string
  building and arena reuse on the reference rows.
- Replace one data structure at a time and keep the same API and checksum.
- Consider pooled/arena APIs only as explicit library types, not as a silent
  change to normal values.

## Regression gates for every PR

- `cargo test --workspace` with `KODE_LEAK_CHECK=1` passes.
- `cargo clippy --workspace --all-targets -- -D warnings` passes.
- `cargo fmt --all --check` passes.
- `./scripts/status.sh --check` and `python3 scripts/site_status.py --check`
  pass when files, counts or docs change.
- `benchmarks/report.md` or `benchmarks/reference/results/` gets before/after
  numbers for any performance PR.
- No workload regresses more than 5% without an explanation.

## Risks

- **RC and threads:** removing atomic reference counts is unsafe when tasks
  share values. Keep atomics unless a whole-program proof or an ADR changes
  this.
- **Bounds checks:** removing a check that guards memory is a safety bug. Use
  differential tests, sanitizers and fuzzing; never trust one benchmark.
- **Benchmark noise:** small sizes are dominated by startup. Medium and large
  sizes are the primary target; small sizes are a diagnostic.
- **Scope:** fixed-width integers, compact layouts and slices touch the type
  system and spec. They must stay separate PRs with ADRs.
- **Hard target:** hand-optimized C++ may stay faster on some flat kernels.
  Report each loss and do not hide it with a geometric mean.

## Start order

1. Phase 0 baseline.
2. Phase 1 item 1 (bounds checks), then item 2 (RC traffic), then item 4
   (copies), then item 3 (startup).
3. Phase 2 after the Phase 1 gates, starting with #113 fixed-width integers and
   a compact-layout ADR.
