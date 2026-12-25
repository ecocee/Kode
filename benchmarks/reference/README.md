# Reference-to-Kode benchmark suite (isolated)

This directory is an isolated benchmark harness for the 16 Reference workloads.
It does not modify Kode's compiler, runtime, or existing `benchmarks/` suite.

## Contents

- `kode/<name>.kode` — Kode translations (15 checksum-exact; `particles.kode` is
  an f64 adaptation and is skipped by the runner because Kode has no `f32`).
- `cpp/<name>.cpp` — C++ implementations adapted from Reference's benchmark
  algorithms, built with `clang++ -O2 -std=c++17` and `-DBENCH_N`.
- `rust/<name>.rs` — one canonical Rust implementation per benchmark, built
  with `rustc --edition=2021 -O -C codegen-units=1`.
- `expected/small/<name>.out` — Reference C++ oracle outputs at the small sizes,
  generated from the fetched reference repository before this suite was written.
- `run.py` — correctness-gated benchmark runner with timing, peak RSS, binary
  size, compile time, repeated runs, warmups and raw JSON storage.
- `results/` — raw JSON results from local runs.

## Correctness gate

For every benchmark and size, all selected implementations are built and run
once **before** any timed run. At the small size the stdout must equal the
Reference oracle in `expected/small/<name>.out`. At medium/large sizes there is no
local Reference compiler, so all implementations must agree with each other; only
rows that pass are timed. Timed runs are checked again against the same
checksum. Checksum failures are recorded and never timed.

Representation notes:

- Kode `graph` uses CSR two-pass, `lru` uses open addressing plus arena
  indices, `bintrees` uses a two-list arena, and `calc` uses an arena with
  explicit error codes. Matching C++ variants / Rust files are listed in
  `run.py` (`cpp_variant` and `rust`).
- Kode's `words` uses the built-in `{string: int}` map; C++ uses
  `unordered_map<string>` and Rust uses `HashMap<&str>`.
- Kode's `particles` is unsupported for exact parity because Kode has no
  32-bit float type. The adaptation uses 64-bit `float` and produces
  `1930703250` instead of Reference's `1930703251`; the runner records a skip.

## Run

From the repository root:

```bash
./target/release/kode --version
python3 benchmarks/reference/run.py --list
python3 benchmarks/reference/run.py --sizes small --reps 3 --warmups 1 \
  --json benchmarks/reference/results/local-small.json
```

Other options:

```bash
python3 benchmarks/reference/run.py --only sum,tree,blur --sizes small
python3 benchmarks/reference/run.py --sizes medium,large --reps 5
python3 benchmarks/reference/run.py --only particles --sizes small --reps 3
```

Medium and large sizes follow Reference's manifest sizes, but were not run locally
for this audit. They need much more time and memory, especially `sum` at
128M, `lru` at 32M, and `blur` at W=8192.

## Measurement method

- Execution time: whole-process wall time (`time.perf_counter`) around the
  binary, after one validation run and `--warmups` warmups; default 3 measured
  repetitions, reported as median/min/max/stdev/mean in JSON.
- Peak memory: maximum resident set size from `/usr/bin/time -l` on macOS
  (bytes) or `/usr/bin/time -v` on Linux (kbytes converted to bytes). `null`
  if unavailable.
- Compilation time: wall time of one `kode build --release`, one `clang++`
  build, or one `rustc` build per benchmark and size.
- Binary size: byte size of the built executable after compilation/stripping
  (`kode build --release` strips symbols).
- Throughput: `size / median_s` as `param_units_per_s`, where `size` is the
  benchmark's main parameter (N, V, depth, or W). For depth benchmarks this is
  a parameter-normalised rate, not a raw node count; raw times and checksums
  are preserved.
- The runner uses system temp directories for build artifacts and removes
  them unless `--keep-build` is passed.

## Important comparison limits

Kode uses signed 64-bit `int`, reference-counted classes, checked indexing/
bytes access, and a different heap/runtime representation from C++ and Rust.
Reference's `bintrees`, `lru`, `sexp`, `calc` and others have different allocation
and layout choices. The runner therefore does not claim Kode is faster than
C++ or Rust from these rows. Results are per-workload and must be read with
the representation notes and raw data.

## Cleanup

No reference repository clone is required to run this suite. `target/reference-ref`
and `target/parity-probe`, used only during development, were removed before
finishing the audit.
