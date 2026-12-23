# Goose-to-Kode parity test groups (isolated)

Run from the repository root:

```bash
./target/release/kode --version
python3 tests/goose-parity/run.py
python3 tests/goose-parity/run.py --group concurrency-threads,lsp-tooling
```

This directory is independent of `tests/run-pass`, `tests/compile-fail` and
Kode's Cargo test suite. It builds and runs small Kode programs in a temporary
directory and writes `results.json` next to the runner.

## Groups

| Group | Cases and what they check |
|---|---|
| `compiler-typechecking` | Recursive enum/optional/class program; type mismatch (`E0203`) and unknown variable (`E0201`) rejected with structured JSON diagnostics. |
| `runtime-errors` | Caught typed `Error`; uncaught division by zero exits non-zero. |
| `memory-safety` | Lists, classes, strings, bytes, StringBuilder under `KODE_LEAK_CHECK=1`; strong cycle leaks by default (`exit 3`) and is reclaimed with `KODE_CYCLE_COLLECT=1` (`exit 0`). |
| `bounds-references` | Valid list/bytes/string indexes pass; list index and bytes `get` past the end trap. |
| `concurrency-threads` | `spawn` + `await` + `Channel<int>`/`Channel<string>` worker; closed-channel receive is catchable. Leak-checked. |
| `optimization-correctness` | Loops, recursion, class fields, strings and lists must match the same expected output in `--opt=none`, `--debug` and `--release`. |
| `differential-opt-levels` | Wrapping integer arithmetic, bit operations, float arithmetic checked across all three optimization modes. |
| `fuzzing-stress` | Deterministic 40-case mutation stress of valid Kode source through `kode check --format=json` (no crash/timeout, valid JSON); checks the 5 existing fuzz targets exist. Full `cargo fuzz` is recorded as a skip because cargo-fuzz is not installed locally. |
| `simd` | Recorded as skipped: Kode has no SIMD language feature or API. |
| `lsp-tooling` | `kode check --format=json` (valid + invalid), `tokens`/`ast`/`mir`, `fmt`/`fmt --check`, `explain E0203`, and framed `kode lsp` initialize/didOpen/shutdown/exit with diagnostics. |
| `cross-platform` | Local macOS build/run, `kode doctor`, CI workflow matrix text; Linux and Windows runtime verification recorded as skips on this macOS host. |

Every pass, failure and skip is stored in `results.json` with the exact command
outcome or skip reason. No unexecuted test is recorded as a pass.
