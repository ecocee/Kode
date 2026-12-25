# Reference-to-Kode parity test and benchmark results

**Date:** 2026-12-23
**Reference:** `the reference repository (URL omitted)`, commit
`6a4acbf24437950c4b6351f7839840149f2415c6` (`master` fetched 2026-12-23)
**Host:** macOS 27.2 arm64, clang 21.0.0, rustc 1.97.1, Kode 0.3.16
**Initial audit:** `docs/audits/reference-verification-audit.md`
**Isolated directories:** `benchmarks/reference/`, `tests/parity/`

## 1. Deliverables

1. Initial audit report: `docs/audits/reference-verification-audit.md`.
2. Reference-to-Kode test mapping and results: this file.
3. Benchmark framework: `benchmarks/reference/run.py`, translations in
   `benchmarks/reference/kode/`, C++ rows in `benchmarks/reference/cpp/`, Rust rows in
   `benchmarks/reference/rust/`, small-size Reference oracle outputs in
   `benchmarks/reference/expected/small/`, and instructions in
   `benchmarks/reference/README.md`.
4. Raw benchmark JSON: `benchmarks/reference/results/local-small.json`.
5. Benchmark summary: `benchmarks/reference/report.md`.
6. Isolated parity test groups: `tests/parity/run.py`, cases in
   `tests/parity/cases/`, instructions in `tests/parity/README.md`,
   raw results in `tests/parity/results.json`.

No existing Kode compiler, runtime, test fixture, CI file or benchmark file was
modified. All new files live under the isolated directories above and this
audit document.

## 2. Test group mapping and local results

Command run: `python3 tests/parity/run.py`

Result: **24 passed, 0 failed, 4 skipped** on macOS arm64.

| Reference area | Kode parity group | Executed local result | Notes / limitations |
|---|---|---|---|
| `typing/`, enum/optional tests, `errors_tc/` | `compiler-typechecking` | 3 pass, 0 fail | Recursive payload enum + optional class program matched; type mismatch reported `E0203`, unknown variable `E0201` through `kode check --format=json`. |
| `runtime/`, error handling | `runtime-errors` | 2 pass, 0 fail | Caught typed `Error(message, code)` and handled expression; division by zero exited non-zero. |
| RC/allocator/cycle/leak tests | `memory-safety` | 2 pass, 0 fail | Lists, classes, strings, bytes, StringBuilder passed with `KODE_LEAK_CHECK=1`; strong 2-node cycle exited 3 by default and exited 0 with `KODE_LEAK_CHECK=1 KODE_CYCLE_COLLECT=1`. |
| Bounds/size checks | `bounds-references` | 3 pass, 0 fail | Valid list/bytes/string indexing passed; list index and bytes `get` past end exited non-zero. |
| `threads/` workers/queues | `concurrency-threads` | 2 pass, 0 fail | `spawn`/`await` worker with `Channel<int>` and `Channel<string>` matched; closed-channel receive was catchable. Leak check passed. |
| `optimizer/` inlining/loops | `optimization-correctness` | 1 pass, 0 fail | Loops, recursion, class traversal and string/list work matched in `--opt=none`, `--debug` and `--release`. |
| O0/O2 differential checks | `differential-opt-levels` | 1 pass, 0 fail | Wrapping arithmetic, bit operations and float arithmetic matched the same expected output in all three modes. |
| `spmd_fuzz.py`, `bce_fuzz.py`, fuzz infrastructure | `fuzzing-stress` | 2 pass, 1 skip | 40 deterministic source mutations through `kode check --format=json`: no crash, no timeout, valid JSON when returned; 5 fuzz targets (`lexer`, `parser`, `sema`, `mir`, `mir_verify`) present. Full `cargo fuzz` was skipped because cargo-fuzz is not installed locally. |
| SIMD/SPMD tests | `simd` | 0 pass, 1 skip | Kode has no SIMD language feature or API. No SIMD test was executed or marked passed. |
| `lsp/` protocol fixtures | `lsp-tooling` | 5 pass, 0 fail | `kode check --format=json` valid and invalid; `tokens`/`ast`/`mir`; `fmt` and `fmt --check`; `explain E0203`; end-to-end framed `kode lsp` initialize/didOpen/shutdown/exit with `E0201` diagnostic. |
| Cross-platform CI | `cross-platform` | 3 pass, 2 skip | Local macOS build/run, `kode doctor`, and CI workflow matrix text checked. Linux and Windows runtime verification skipped: not available on this macOS arm64 host. |

Skipped items are explicit records in `tests/parity/results.json`; they are
not counted as passes. No Linux sanitizer, Windows build, Linux build, or
cargo-fuzz run was executed for this task.

## 3. Benchmark comparison results

See `benchmarks/reference/report.md` for the full small-size table and
`benchmarks/reference/results/local-small.json` for per-run samples, compile times,
binary sizes and peak RSS.

Summary of local run:

- 47 timed rows passed correctness before timing (`15 Kode`, `16 C++`,
  `16 Rust`); 1 row skipped (`particles` Kode).
- All 16 C++ and all 16 Rust small rows matched the Reference small-size oracle.
- All 15 supported Kode small rows matched the Reference small-size oracle exactly.
- Kode `particles` is unsupported for exact parity: Kode has only 64-bit
  `float`; the adapted file gives `1930703250` versus Reference's `1930703251`.
- In these small-size measurements Kode was slower than both C++ and Rust in
  every supported row. This is reported as a loss, not hidden or generalized.
- Medium and large manifest sizes were not run locally. Results at those sizes
  are not claimed.
- The benchmark rows use different representations as documented in
  `benchmarks/reference/README.md` (for example Kode `words` uses the built-in map,
  Kode `sexp` uses owned name lists and class references, Kode `lru` uses
  open-addressed arena indices). These are workload equivalences where exact
  checksums were preserved, not identical memory layouts.

## 4. Reproducible instructions

```bash
# From the Kode repository root
./target/release/kode --version
python3 benchmarks/reference/run.py --list
python3 benchmarks/reference/run.py --sizes small --reps 3 --warmups 1 \
  --json benchmarks/reference/results/local-small.json
python3 tests/parity/run.py
python3 tests/parity/run.py --group concurrency-threads,lsp-tooling
```

The benchmark runner builds in a system temporary directory and deletes it,
unless `--keep-build` is used. The parity runner also uses a temporary directory
and deletes it. Neither runner modifies the Kode repository outside its raw
results path.

The reference repository clone and development probes (`target/reference-ref/`,
`target/parity-probe/`) were temporary and were removed. They are not part of
this deliverable.

## 5. Remaining limitations

1. **No local Reference compiler run:** small expected outputs come from Reference's
   original C++ reference implementations built from the fetched Reference commit.
   No Reference compiler, JIT, or Reference runtime binary was run locally, so Reference's
   own benchmark timings at any size are not compared here with new runs.
2. **Only small sizes:** medium/large rows are supported by the runner but were
   not executed. No extrapolation is made.
3. **Kode fixed-width types:** Kode has no `f32`, `i32`, `u32`, `u64` or `u8`
   user types. `particles` is skipped; `u64` checksums and xorshift use exact
   signed-bit-pattern helpers, which is part of Kode's measured cost.
4. **Unsupported Kode features:** no SIMD/SPMD, `par for`, pools, relative
   references, variable-size enum layouts, coroutines, borrow checker, or
   compile-time `checkfree`/BCE contract. Reference tests for those remain
   unadapted or only conceptually mapped.
5. **Sanitizers and platforms:** Kode's sanitizer CI instruments generated code,
   not the Rust runtime; no sanitizer, Linux, or Windows run was done locally.
   Only macOS arm64 results are verified here.
6. **Fuzzing:** the local run used deterministic mutation stress and checked
   fuzz-target presence. It did not run coverage-guided cargo-fuzz, and no
   runtime fuzzing was performed.
7. **Safety claims:** Kode reference counting, checked bounds, leak checks and
   opt-in cycle collection do not prove stronger memory safety than Rust's
   ownership/borrow system. No evidence here supports that claim.
8. **Performance claims:** the small runs show Kode losses versus both C++ and
   Rust. Different representations and runtimes mean these rows do not isolate
   compiler quality; no general "Kode slower/faster than language X" claim is
   made.

## 6. Verification commands run

- All 16 Kode/C++/Rust implementations checked against
  `benchmarks/reference/expected/small/<name>.out` during development; all C++/Rust
  matched and 15/16 Kode matched (particles mismatch documented).
- `python3 benchmarks/reference/run.py --sizes small --reps 3 --warmups 1 --json
  benchmarks/reference/results/local-small.json`: exit 0, 47 timed rows passed,
  1 skipped.
- `python3 tests/parity/run.py`: exit 0, 24 passed, 0 failed, 4 skipped.
- No Kode existing test suite or build command was altered or run as part of
  this isolated work.
