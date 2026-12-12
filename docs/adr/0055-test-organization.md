# ADR 0055: Test organization

Status: **accepted** for the repository restructure.

## Context

`tests/` mixes suite folders (`run-pass/`, `compile-fail/`, `compile-pass/`,
`kode-test/`) with loose files (`db_postsleep.kode`, `pg_pool_test.kode`) and a
folder (`http/`) at the root. The standard library has no dedicated tests.

## Decision

1. Keep `tests/run-pass/`, `tests/compile-fail/` and `tests/compile-pass/` as the
   language conformance suites. The existing file format is unchanged.
2. Add `tests/std/` for standard-library behavior, one folder per module. A test
   is a `.kode` file with an optional `.out` file, the same format as run-pass.
3. Add `tests/integration/` for programs that need a server, a database or
   another external service. Move `db_postsleep.kode`, `pg_pool_test.kode` and
   `http/` there.
4. Add `tests/README.md` with one command per suite and the requirements of each.
5. CI keeps running the conformance suites on every platform. Integration suites
   run only where their service exists.
6. A new feature starts as a test file in the correct suite, as the current
   project rules require.

## Consequences

- Every suite has a predictable location and command.
- Moving integration files is a `git mv` plus a path update in CI and docs.
- Standard-library tests can grow without mixing into language conformance.

## Alternatives considered

- One `tests/` folder with prefixes: rejected; prefixes hide the suite.
- A separate test crate per suite: rejected; more manifests for no gate.
