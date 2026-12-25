# Reference-to-Kode benchmark results (local small-size run)

**Date:** 2026-12-23
**Host:** macOS 27.2 arm64, Apple clang 21.0.0, rustc 1.97.1, Kode 0.3.16
**Raw data:** `benchmarks/reference/results/local-small.json`
**Runner:** `python3 benchmarks/reference/run.py --sizes small --reps 3 --warmups 1 --json benchmarks/reference/results/local-small.json`

## Correctness and scope

- 16 Reference workloads: all 16 C++ and Rust rows built, ran and matched the
  Reference small-size oracle checksum.
- Kode: 15 of 16 rows built, ran and matched the exact Reference oracle checksum.
- `particles` Kode row is skipped: Kode has no `f32`; the f64 adaptation in
  `benchmarks/reference/kode/particles.kode` gives `1930703250` versus Reference's
  `1930703251`, so it is not timed or claimed as equivalent.
- Every timed row is validation-checked before timing and re-checked on each
  timed run. There were 47 timed rows (`15 Kode + 16 C++ + 16 Rust`) and one
  recorded skip.
- Only small sizes were run locally. Medium and large sizes from Reference's
  manifest were not run. No claim is made about larger sizes.

## Small-size measurements

Time is median whole-process wall time in milliseconds over 3 measured runs
after 1 warmup. Memory is the maximum peak RSS observed across measured runs.
Binary size is the stripped executable size for Kode `--release`, clang++ `-O2`,
and rustc `-O -C codegen-units=1`. Compile time is one build wall time.

| Benchmark | Kode (ms / MB / KB / compile s) | C++ (ms / MB / KB / compile s) | Rust (ms / MB / KB / compile s) |
|---|---:|---:|---:|
| sum | 12.50 / 11.5 / 346 / 0.08 | 5.65 / 9.5 / 34 / 0.28 | 5.80 / 5.6 / 455 / 0.15 |
| push | 36.32 / 72.9 / 346 / 0.07 | 6.25 / 17.4 / 34 / 0.24 | 5.45 / 9.7 / 456 / 0.09 |
| strlist | 70.65 / 18.5 / 363 / 0.07 | 11.83 / 17.8 / 35 / 0.22 | 14.97 / 14.7 / 456 / 0.11 |
| records | 75.29 / 42.4 / 363 / 0.08 | 24.64 / 40.8 / 38 / 0.25 | 18.81 / 21.1 / 456 / 0.09 |
| tree | 13.30 / 10.9 / 346 / 0.07 | 6.58 / 5.7 / 33 / 0.19 | 6.23 / 5.8 / 456 / 0.07 |
| interp | 11.06 / 3.7 / 362 / 0.07 | 4.63 / 2.5 / 34 / 0.21 | 4.36 / 3.0 / 456 / 0.08 |
| graph | 23.13 / 28.1 / 346 / 0.08 | 14.81 / 12.5 / 34 / 0.22 | 15.43 / 12.6 / 455 / 0.10 |
| words | 83.90 / 41.4 / 363 / 0.07 | 32.69 / 30.9 / 37 / 0.28 | 29.45 / 20.5 / 474 / 0.18 |
| particles | skipped (no f32) | 17.72 / 3.9 / 34 / 0.22 | 15.73 / 4.1 / 455 / 0.09 |
| sexp | 299.33 / 322.4 / 363 / 0.09 | 83.96 / 96.9 / 35 / 0.23 | 73.15 / 48.1 / 456 / 0.11 |
| lru | 62.13 / 20.0 / 363 / 0.09 | 32.77 / 13.5 / 35 / 0.24 | 35.35 / 11.8 / 456 / 0.11 |
| scene | 45.37 / 27.8 / 363 / 0.09 | 12.22 / 7.0 / 35 / 0.22 | 11.11 / 7.3 / 456 / 0.09 |
| calc | 98.61 / 2.0 / 363 / 0.09 | 34.31 / 1.7 / 35 / 0.23 | 28.29 / 1.8 / 456 / 0.11 |
| bintrees | 33.48 / 5.5 / 346 / 0.06 | 18.19 / 3.7 / 34 / 0.20 | 15.98 / 3.4 / 456 / 0.10 |
| respond | 197.50 / 1.9 / 363 / 0.09 | 69.22 / 1.8 / 35 / 0.24 | 74.06 / 2.0 / 456 / 0.12 |
| blur | 39.23 / 9.8 / 346 / 0.07 | 26.25 / 4.4 / 34 / 0.21 | 7.06 / 5.4 / 455 / 0.09 |

## Transparent interpretation

- In this small-size run, Kode is slower than both C++ and Rust on every
  benchmark where an exact row exists. Kode is not claimed faster anywhere.
- Peak RSS includes the runtime and program heap. `sexp` is the largest RSS row
  for Kode (about 322 MB) because the Kode translation stores symbol names as
  owned lists of ints and class references instead of relative pool offsets;
  C++ arena uses about 97 MB and Rust about 48 MB by default.
- C++ and Rust binaries are smaller than Kode binaries in this run. Kode
  `push`, `strlist`, `records`, `words`, `sexp` and others also include
  reference-counting and different object layouts.
- `blur` has very different C++ and Rust times here (26.25 ms versus 7.06 ms);
  the Rust file is `blur_index.rs` and the C++ file is flat indexing variant 0.
  This shows why C++/Rust are reference rows, not a single "language speed"
  ranking.
- The timed rows measure whole-process time including startup, input
  generation, verification work and teardown where the algorithm does so.
  Small sizes are sensitive to startup and allocation effects.
- These results do not establish memory-safety superiority for Kode over Rust.
  Kode has reference counting, checked runtime bounds, leak checks and an
  opt-in single-thread cycle collector, while Rust has compile-time ownership
  and borrow rules; no comparative safety experiment was run here.

## Re-run

```bash
python3 benchmarks/reference/run.py --sizes small --reps 3 --warmups 1 \
  --json benchmarks/reference/results/local-small.json
```

Medium/large sizes are supported by `--sizes medium` / `--sizes large`, but
were not run. See `benchmarks/reference/README.md` for representation notes and
raw JSON fields.
