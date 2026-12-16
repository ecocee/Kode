# Database support architecture

This document is the authoritative design for database connectivity in Kode. It
supersedes ad-hoc notes in the specification, the wiki, and the production
readiness tracker. Those documents link here instead of repeating the design.

## 1. Principle: the compiler stays database-free

Kode's compiler, MIR, LLVM backend, and core runtime must not depend on any
database technology. PostgreSQL (or any other database) is provided by an
official, independently versioned package, not by the compiler or the core
runtime. The compiler only provides the language and runtime capabilities that
such a package needs (networking, TLS, async execution, memory management,
error handling).

This keeps the compiler small, keeps database code replaceable, and lets
database drivers evolve on their own release cycle.

## 2. Current state (verified in source)

PostgreSQL support exists today, but it is coupled to the compiler:

- `crates/kode-sema/src/std_fns.rs` registers `pg_*` and `pg_pool_*` as
  built-in standard functions.
- `crates/kode-rt/src/pg*.rs` implements a PostgreSQL wire-protocol client,
  SCRAM authentication, connection pooling, and JSON result mapping.
- The wiki page `docs/wiki/26-database-postgresql.md` and the specification
  describe this built-in API.

Status labels:

- **Implemented (built-in, coupled):** connection, exec, query with `$1`
  parameters, connection pooling, opportunistic TLS, SCRAM authentication,
  JSON result mapping.
- **Not implemented:** prepared statements, transactions/rollback, typed row
  mapping, cancellation, `COPY`, binary format, notifications, arrays/composite
  types as parameters, `md5` auth, forced TLS modes.

This built-in implementation is retained for compatibility. A future migration
moves it into an official package (section 4). No compiler semantics, runtime
ABI, memory model, or public API changes are made by this documentation task.

## 3. Target architecture

### 3.1 Package model

The driver ships as an official package, for example `kode-pg`, with its own
manifest and version:

```toml
[package]
name = "kode-pg"
version = "0.1.0"
root = "src"
kode = "0.3"
```

A program depends on it by path (today) or, once a registry exists, by name:

```toml
[dependencies]
pg = { path = "../kode-pg" }
```

```kode skip
import "pg/pg" as pg

db = pg.connect("postgres://user:pass@127.0.0.1:5432/app")
rows = pg.query(db, "select id, name from t where id = $1", [json.int(1)])
pg.close(db)
```

Only items marked `pub` are visible, so the driver can keep internals private.

### 3.2 What the compiler must provide

For a database package to work without compiler changes, the language needs:

- Networking primitives (TCP sockets, or an `http`-style client module).
- TLS (optional at first; the current runtime already has TLS for HTTP).
- Async execution (`spawn`/`await`, channels) or blocking calls.
- JSON construction and parsing (already available).
- Error handling (`throw`, `try`/`catch`, `Error`).
- Memory management (reference counting, already provided).

If a capability is missing, it is recorded as a future requirement in section 7
instead of being implemented here.

### 3.3 Replaceability

The driver is replaceable: a program can swap `kode-pg` for another
implementation (a different wire-protocol client, or one backed by an external
native library) without changing compiler internals. The API contract in
section 5 is the stable boundary.

## 4. Migration from built-in to package

1. Freeze the built-in `pg_*` API as the initial contract of `kode-pg`.
2. Create `kode-pg` that reproduces the built-in behaviour using only public
   language and runtime capabilities.
3. Mark the built-in functions as deprecated in a later edition.
4. Remove the built-in functions only after the package passes conformance and
   the deprecation period ends.

No step changes compiler semantics or the runtime ABI.

## 5. Proposed PostgreSQL package API

The following API is proposed. Items already implemented by the built-in client
are marked **implemented**; the rest are **proposed**.

### 5.1 Connection

- `pg.connect(url: string) -> Conn` (implemented)
- `pg.close(conn: Conn)` (implemented)

URL form: `postgres://user:password@host:port/database?sslmode=...`.

### 5.2 Configuration and pooling

- `pg.pool(url, min, max, idle_timeout_ms) -> Pool` (implemented)
- `pg.pool_connect(pool) -> Conn` (implemented)
- `pg.pool_release(conn)` (implemented)
- `pg.pool_close(pool)` (implemented)
- `pg.pool_query(pool, sql, params) -> Result` (implemented)
- `pg.pool_exec(pool, sql) -> Result` (implemented)

Proposed: named configuration objects, retry policy, health checks, metrics.

### 5.3 Authentication

- Cleartext and `scram-sha-256` (implemented).
- `md5` rejected (implemented behaviour).
- Proposed: additional mechanisms as needed.

### 5.4 TLS

- Opportunistic TLS with webpki verification (implemented).
- `sslmode=disable` (implemented).
- Proposed: `require`, `verify-ca`, `verify-full` forced modes.

### 5.5 Queries and parameters

- `pg.exec(conn, sql) -> Result` (implemented)
- `pg.query(conn, sql, params: [json]) -> Result` (implemented)
- Parameters sent in text format; supported types listed in section 6.
- Proposed: prepared statements, binary format, `COPY`.

### 5.6 Transactions

Proposed:

```kode skip
// hypothetical (proposed) API
tx = pg.begin(conn)
pg.exec_tx(tx, "insert into t values ($1)", [json.int(1)])
pg.commit(tx)   // or pg.rollback(tx)
```

### 5.7 Typed row mapping

Proposed: map rows to classes or records using column names, with NULL handling.

### 5.8 Asynchronous execution

Proposed: non-blocking queries using `spawn`/`await` or channels, without
changing the concurrency model.

### 5.9 Error handling

- Server errors raise `Error` with message starting with the SQLSTATE
  (implemented).
- Proposed: typed error variants, retryable-error classification.

### 5.10 Resource cleanup

- `pg.close` is idempotent (implemented).
- Proposed: `defer`/`finally` integration examples, pool drain.

## 6. Type mapping (implemented)

| PostgreSQL type | Kode JSON type |
|---|---|
| bool | bool |
| int2, int4, int8, oid | int |
| float4, float8 | float |
| text, varchar, others | string (as text) |
| NULL | json.null() |

## 7. Missing capabilities (future requirements)

- Prepared statements and binary protocol.
- Transactions and rollback.
- Typed row mapping.
- Forced TLS modes and `md5`.
- `COPY`, notifications, cancellation.
- Arrays and composite types as parameters.
- Async/non-blocking driver.
- A package registry and version resolution (today dependencies are path-based).

## 8. Native wire protocol vs external library

Two options are possible. The trade-offs are documented; no premature commitment
is made.

- **Native wire-protocol implementation (current):** full control, no native
  dependency, easier to audit and ship as a Kode package, but requires
  maintaining protocol, auth, and TLS code in Kode.
- **External native library (e.g. libpq):** reuses a mature implementation and
  its features, but adds a native dependency, ABI/version coupling, and
  packaging complexity, and conflicts with the goal of one self-contained binary.

Recommendation: start with the native implementation (already done) and revisit
the external-library option only if a feature cannot be delivered natively.

## 9. Adding other databases

Other databases follow the same pattern: an independent package implementing the
common concepts (connection, query, result, pool, error) using only public
language and runtime capabilities. No compiler changes are needed. A shared
interface package can define the contract so programs can swap drivers.

## 10. Related documents

- `docs/packages.md` — package and dependency model.
- `docs/architecture.md` — compiler pipeline.
- `docs/spec/13-stdlib.md` — current standard library.
- `docs/PRODUCTION_READINESS.md` — production tracker.
- `docs/wiki/26-database-postgresql.md` — wiki reference.
- ADR 0052 — this decision.