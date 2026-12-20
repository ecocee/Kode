# Testing

`cargo test --workspace` is the whole suite. It is organised in layers, and each
one exists because something slipped past the layer above it.

## Conformance: the language in executable form

`crates/kode-cli/tests/conformance.rs`:

- `tests/run-pass/*.kode` with `*.out`: the program must compile, run, print
  exactly the `.out` text, and pass the leak check (`KODE_LEAK_CHECK=1`).
- `tests/compile-fail/*.kode` with `*.err`: `kode check --strict --format=json`
  must fail with every error code in the `.err` file (one per line, or space
  separated when a case proves two rules at once; other diagnostics the program
  also reports are allowed).
- `tests/compile-pass/*.kode`: `kode check --strict` must succeed. These
  programs have no `.out`; they pin down that a construct type-checks.

These files are the specification in executable form. When the implementation
changes (even to another language), they stay.

## Tooling contracts

| Test | What it pins |
| --- | --- |
| `tests/robustness.rs` | bad input is diagnosed, never aborted: missing files, folders, non-UTF-8, random bytes, truncated constructs, nesting past 128 levels (`E0118`), and a successful build that stays quiet on stderr |
| `tests/lsp.rs` | `kode lsp` answers `initialize`, publishes diagnostics for an unsaved buffer, checks an edited buffer once the typing pauses, ignores unknown methods without dying |
| `tests/fmt_idempotent.rs` | `kode fmt` formats a tree in one pass and changes nothing on the second, and the committed programs already satisfy the `--check` CI runs |
| `tests/explain_codes.rs` | every code in `docs/reference/errors/index.md` resolves through `kode explain`, and an invented code does not |
| `tests/throwing_builtins.rs` | every throwing row in `kode_sema::std_fns::STD` raises into a `catch`, and the table and the cases agree in both directions |
| `tests/dumps.rs`, `tests/llvm_conformance.rs` | the reference dumps (`kode tokens`, `kode ast`, `kode mir`) and the IR the backend emits |
| `tests/packages.rs`, `tests/router_server.rs`, `tests/http_client.rs`, `tests/pg_client.rs` | manifests and locks, routing, the HTTP client, the Postgres client |

## Layout and prerequisites

The suite table, including which tests need a service, is in
[`tests/README.md`](../../tests/README.md). Standard-library tests live in
`tests/std/` and run through `scripts/test-std.sh`; the rules are in
[`tests/std/README.md`](../../tests/std/README.md). Programs that need a live
PostgreSQL or HTTP service are in `tests/integration/` and are run by hand.

## Differential: the port against the compiler

`./scripts/selfhost.sh` compares the self-hosted front end in `selfhost/` with the
Rust compiler byte for byte: `stage0` records the oracle and proves it is stable,
`stage1` compares token dumps, `parse` compares trees and diagnostics case by
case, `check` compares error codes over `tests/{compile-fail,run-pass}` and the
port's own sources, `mir` and `run` compare dumps, output and exit codes, and
`corpus` re-runs the checks over `tests/run-pass` while regenerating the
out-of-scope ledger so a program cannot silently leave or join it. CI runs those
gates; nothing above replaced them.

## Mutation checks

A test that passes is not yet evidence that it can fail. Before a test is
trusted, the behaviour it guards is broken on purpose and the test is watched
failing, then restored. The checks done during this remediation:

| Break | Test that caught it |
| --- | --- |
| `chr` no longer marked as throwing in `std_fns` | `throwing_builtins` (error leaked, exit 3) |
| LSP debounce raised from 120 ms to 3 s | `a_change_without_a_following_request_is_published_after_the_pause` |
| The version in `docs/STATUS.md` bumped without regenerating the site snapshot | `python3 scripts/site_status.py --check` |
| A report header left at the previous version | `python3 benchmarks/run.py --check` |

This is a checklist, not `cargo-mutants`: the project avoids adding dependencies,
and these four cover the places where a silent pass was the actual risk.

## Fuzzing and sanitizers

`fuzz/` holds cargo-fuzz targets for the lexer, parser, semantic checker, MIR
lowerer and MIR verifier. `scripts/fuzz-smoke.sh` reseeds them from the existing
Kode tests and runs each target with a fixed seed; `.github/workflows/fuzz.yml`
runs a short smoke on pull requests and a larger scheduled run. Crash artifacts
are kept and converted into regression tests. The sanitizer matrix is described
in [memory/sanitizers.md](memory/sanitizers.md).

## What is not covered

- Fuzzing covers the compiler front end and MIR, not the LLVM backend or the
  runtime's network parsers; `arbitrary_bytes_never_abort` is a fixed
  compiler-input smoke test, not a fuzzer for compiled programs.
- No coverage measurement and no performance gate in CI; the benchmark report is
  evidence, not a threshold.
- The self-hosted port's code generator does not exist yet, so nothing compares
  generated code between the two implementations.
