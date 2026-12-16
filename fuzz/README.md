# Compiler fuzzing

This directory holds `cargo-fuzz` targets for the compiler stages:

| Target | Exercises |
| --- | --- |
| `lexer` | `kode_syntax::lexer::lex` |
| `parser` | `kode_syntax::parse_source` |
| `sema` | parser output through `kode_sema::check` |
| `mir` | checked programs through `kode_mir::lower` |
| `mir_verify` | checked programs through `kode_mir::lower` and the MIR verifier |

The targets are separate from the main Cargo workspace so normal builds do not
need `libfuzzer-sys` or a nightly toolchain.

## Setup

```bash
cargo install cargo-fuzz
rustup toolchain install nightly
```

## Run a short smoke

```bash
./scripts/fuzz-smoke.sh 128
```

The smoke script rebuilds `fuzz/corpus/<target>/` from `.kode` files under
`tests/run-pass`, `tests/compile-fail`, `tests/compile-pass` and
`selfhost/spec`, then runs each target with a fixed seed. The generated corpus,
build output and crash artifacts are ignored by git.

`./fuzz/seed-corpus.sh` keeps existing corpus entries; `--clean` removes them
before seeding. The smoke script uses `--clean` so repeated smoke runs see the
same seed set.

Crash artifacts are kept in `fuzz/artifacts/<target>/`. A non-zero fuzz exit or
a new artifact makes the smoke fail; old artifacts are not deleted. The smoke
script does not remove or overwrite existing crash artifacts.

## Run a longer fuzz session

```bash
./fuzz/seed-corpus.sh
cargo +nightly fuzz run parser
```

## One-hour seeded run

This command has not been recorded as passed yet. Run it from the repository
root after preparing the seed corpus:

```bash
./fuzz/seed-corpus.sh --clean
cargo +nightly fuzz run mir_verify -- -max_total_time=3600 -seed=1
```

Expected result: the process exits 0 after roughly one hour of fuzzing and
prints libFuzzer's completion summary. If libFuzzer finds a failure, it exits
non-zero and writes the input to `fuzz/artifacts/mir_verify/crash-<hash>`. Keep
that file, reproduce it with `cargo +nightly fuzz run mir_verify <artifact>`,
minimise it with `cargo +nightly fuzz tmin mir_verify <artifact>`, and add a
regression test as described below. Do not delete the artifact or claim the run
passed.

The same command works for each target by replacing `mir_verify` with `lexer`,
`parser`, `sema` or `mir`.

## CI

`.github/workflows/fuzz.yml` runs a short seeded smoke on pull requests (128
runs) and a larger smoke on the weekly schedule and manual dispatch (2048
runs). The workflow uploads `fuzz/artifacts/` when a run fails.

## Handling a crash

1. Reproduce the input with `cargo +nightly fuzz run <target> <artifact>`.
2. Minimise it with `cargo +nightly fuzz tmin <target> <artifact>`.
3. Turn the minimised input into a deterministic regression test:
   - a compiler panic or internal verifier failure goes in the relevant crate's
     unit tests or `tests/compile-fail` when it should be a diagnostic;
   - a valid program that should work goes in `tests/run-pass` with a `.out`;
   - a malformed program that must be rejected goes in `tests/compile-fail` with
     its `.err` code.
4. Keep the minimised input in `fuzz/corpus/<target>/` or the matching test
   directory so the next run checks it again.

Do not patch over a panic by disabling the failing test or weakening a gate.
