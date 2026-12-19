# Testing

`cargo test --workspace` runs the whole Rust and conformance suite. The layers,
what each proves and what is not covered are described in
[architecture/testing.md](architecture/testing.md); the suite table and layout
are in [tests/README.md](../tests/README.md).

## Main suites

| Layer | Command | What it proves |
| --- | --- | --- |
| Conformance | `cargo test -p kode-cli --test conformance` | run-pass output, compile-fail error codes, compile-pass checking, `kode test` blocks, leak checks |
| Runtime semantics | `cargo test -p kode-cli --test llvm_conformance` and `memory_safety` | generated behavior and memory safety |
| Tooling contracts | `cargo test -p kode-cli --test fmt_idempotent` etc. | formatter, LSP, diagnostics, packages, HTTP and PostgreSQL client |
| Standard library | `./scripts/test-std.sh` | `tests/std/` outputs |
| Self-host parity | `./scripts/selfhost.sh all` | byte-for-byte front end and MIR parity with the Rust compiler |
| Fuzz smoke | `./scripts/fuzz-smoke.sh 128` | compiler stages do not crash on mutated inputs (needs cargo-fuzz and nightly) |
| Sanitizers | `./scripts/sanitize.sh` | ASan, UBSan and TSan conformance matrices (where supported) |
| Docs and versions | see [DEVELOPMENT.md](DEVELOPMENT.md) | links, doc examples, status facts, site snapshot and version consistency |

The conformance suite sets `KODE_LEAK_CHECK=1`, so a reference-count regression
fails a test. Programs that need a live PostgreSQL server use
`KODE_TEST_PG_URL`; without it those cases are skipped rather than given a
default connection.

## Regression expectations

Every fixed bug gets a regression test. A compiler or language behavior test
starts in `tests/run-pass/` (`.kode` plus `.out`) or `tests/compile-fail/`
(`.kode` plus `.err`); a tooling or runtime defect gets a Rust test. Fuzz crashes
are minimised and added to the matching suite. Do not remove or weaken an
existing test to make a build pass; record pre-existing failures separately.
