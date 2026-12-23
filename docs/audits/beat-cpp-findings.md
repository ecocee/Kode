# Beat C++ findings (2026-12-23)

Snapshot of the performance gap after the changes in
[PR #130](https://github.com/ecocee/Kode/pull/130). This page records evidence
and open work. It is not a current performance claim. For the current numbers,
read `benchmarks/report.md` and the reference benchmark report from
[PR #123](https://github.com/ecocee/Kode/pull/123).

## Status

- All 15 supported Kode reference small benchmarks matched C++ output and
  passed `KODE_LEAK_CHECK=1`.
- Kode was still slower than C++ on every supported row.
- `particles` is skipped because Kode lacks `f32`; see
  [#113](https://github.com/ecocee/Kode/issues/113).

The local small-size reference run used alternating runs on macOS arm64 on a
shared machine with background load. Treat single-digit differences as noise.
Use interleaved runs for new comparisons.

| workload | Kode (ms) | C++ (ms) | ratio | main suspected cost |
|---|---:|---:|---:|---|
| sum | 8.5 | 4.5 | 1.87x | bounds checks, integer checks |
| push | 33.9 | 5.1 | 6.60x | list growth and allocation |
| strlist | 26.1 | 11.0 | 2.36x | string allocation, RC copies |
| records | 50.7 | 23.7 | 2.14x | object allocation and layout |
| tree | 8.1 | 5.4 | 1.50x | object allocation |
| interp | 5.8 | 2.9 | 2.04x | dispatch, allocation |
| graph | 20.6 | 14.0 | 1.47x | list and map access |
| words | 59.2 | 32.4 | 1.82x | string split, map lookup |
| sexp | 370.5 | 104.4 | 3.55x | many small strings and lists |
| lru | 68.2 | 36.0 | 1.89x | map lookup and allocation |
| scene | 47.4 | 14.1 | 3.35x | temporary strings and allocations |
| calc | 123.9 | 42.8 | 2.90x | parsing allocations, string work |
| bintrees | 39.3 | 22.8 | 1.72x | object allocation |
| respond | 216.9 | 82.0 | 2.64x | strings and protocol work |
| blur | 42.7 | 34.8 | 1.23x | bounds checks and loop code |

Earlier local standard-suite medians from `benchmarks/report.md` show the same
trend: `fib` 1.14x, `mandel` 1.19x, `collatz` 1.48x, `loop_mod` 1.71x, and
`sieve` 2.88x C `-O2`.

## Why Kode is slower

1. **Heap objects and pointer jumps.** Lists, strings, maps and records have a
   heap header and reference count. C++ keeps values inline in vectors and
   strings. Small strings, small lists and records still need extra
   allocations.
2. **Reference counting.** PR #130 removed retain/release pairs in proven
   read-only loops and outlined slow paths. Building, copying, inserting and
   updating collections still pays retain/release costs.
3. **Bounds and overflow checks.** Checked indexing and checked integer math
   add branches in hot loops. PR #130 added `noalias` metadata and a
   speculative checked-arithmetic path, but many checks remain.
4. **No small-value storage.** Kode has no small-string storage, no inline
   small-list storage and no compact record layout. Short strings and small
   lists always need heap objects.
5. **Small optimizer.** Kode's MIR optimizer has limited escape analysis,
   devirtualization and loop optimization. LLVM sees repeated runtime calls
   and cold fallback paths. Clang on C++ sees plain arrays and containers.
6. **Runtime data paths.** Map lookup, string splitting and formatting use
   general runtime helpers with hashing and temporary allocations.

Measured gains from PR #130 on an earlier alternating local run: `strlist`
about 71.0 ms to 32.0 ms, `records` 74.8 ms to 51.4 ms, and `words` 86.7 ms to
66.0 ms. Values are approximate. The remaining gaps are listed above.

## Open issues and help wanted

- [#131](https://github.com/ecocee/Kode/issues/131) — tracking issue and call
  for help.
- [#117](https://github.com/ecocee/Kode/issues/117) — sieve performance gap.
- [#119](https://github.com/ecocee/Kode/issues/119) — reference-counting
  measurement and memory-model trade-off.
- [#132](https://github.com/ecocee/Kode/issues/132) — heap object overhead and
  inline small-string/list storage.
- [#133](https://github.com/ecocee/Kode/issues/133) — remaining reference-count
  traffic in collection build and copy paths.
- [#134](https://github.com/ecocee/Kode/issues/134) — bounds and
  checked-arithmetic branches in hot loops.
- [#135](https://github.com/ecocee/Kode/issues/135) — allocation cost for small
  objects, lists and temporary strings.
- [#136](https://github.com/ecocee/Kode/issues/136) — map lookup, string
  splitting and formatting paths.
- [#137](https://github.com/ecocee/Kode/issues/137) — escape analysis,
  devirtualization and MIR loop optimizations.

Developers can help with profiling, compiler passes, runtime tuning, benchmark
stability and documentation. Claim one issue and state the workload and
measurement plan.

## Rules for a change

- Start from `origin/main`, branch by intent, and open a PR against `main`.
- Sign commits with `git commit -s`.
- Add before/after numbers to `benchmarks/report.md` or the reference
  benchmark report. Do not make a performance claim without measurements.
- Run `cargo test --workspace`, `cargo clippy --workspace` and
  `cargo fmt --all -- --check`.
- Memory-layout, ownership-model and backend changes need an ADR and
  maintainer approval.
- Do not copy syntax, memory model, file extension or benchmark files from
  another language. Kode rows stay `.kode`; reference rows stay `.cpp` and
  `.rs`.
