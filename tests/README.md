# Tests

`cargo test --workspace` runs every suite. No test needs a network service
except the two marked below.

| Suite | Command | Needs | Time |
| --- | --- | --- | --- |
| run-pass | `cargo test -p kode-cli --test conformance run_pass` | nothing | ~2 min |
| compile-fail | `cargo test -p kode-cli --test conformance compile_fail` | nothing | ~1 min |
| compile-pass | `cargo test -p kode-cli --test conformance compile_pass` | nothing | seconds |
| `kode test` blocks | `cargo test -p kode-cli --test conformance kode_test_command` | nothing | seconds |
| memory safety | `cargo test -p kode-cli --test memory_safety` | nothing | ~1 min |
| LLVM conformance | `cargo test -p kode-cli --test llvm_conformance` | a working LLVM/LLD | ~1 min |
| HTTP client | `cargo test -p kode-cli --test http_client` | nothing (starts its own server) | ~10 s |
| HTTP router | `cargo test -p kode-cli --test router_server` | nothing (runs `examples/web/api.kode`) | ~10 s |
| PostgreSQL client | `cargo test -p kode-cli --test pg_client` | `KODE_TEST_PG_URL` | ~10 s |
| std library | see [std/README.md](std/README.md) | nothing | — |

## Layout

| Path | What lives there |
| --- | --- |
| `run-pass/` | programs that must compile, run and match a `.out` file |
| `compile-fail/` | programs that must fail with the codes in a `.err` file |
| `compile-pass/` | programs that must pass `kode check --strict` and have no `.out` |
| `kode-test/` | programs with `test` blocks, run through `kode test` |
| `std/` | standard-library tests, one folder per module (see its README) |
| `integration/` | programs that need a live service or a manual run |

## Integration programs

These are not discovered by `cargo test`. Run them by hand.

| Program | Prerequisite |
| --- | --- |
| `integration/db_postsleep.kode` | none; checks that `now_ns()` advances |
| `integration/pg_pool_test.kode` | a PostgreSQL server and `KODE_TEST_PG_URL` |
| `integration/http/server.kode` | none; `kode run tests/integration/http/server.kode -- 8080` |

The PostgreSQL URL is the same one `pg_client.rs` reads, for example
`postgres://bench:bench@127.0.0.1:55432/kode_bench?sslmode=disable`. If the
variable is missing, skip the program; do not add a default that hides the
setup.

## Conventions

- One behavior per file. The file name says what it proves.
- `run-pass/` programs print exactly what their `.out` file holds.
- Keep a new suite next to the layer it tests, not in `integration/`, unless it
  needs a service.
