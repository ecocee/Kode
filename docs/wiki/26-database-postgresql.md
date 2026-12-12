<p align="center">
  <img src="banner.svg" alt="Kode" width="480" />
</p>

# PostgreSQL

## In this article

- [Status and roadmap](#status-and-roadmap)
- [Connecting](#connecting)
- [Queries](#queries)
- [Column types](#column-types)
- [Connection pooling](#connection-pooling)
- [TLS](#tls)
- [Limitations](#limitations)
- [Proposed API](#proposed-api)

> Status: the `pg` module is currently a **built-in runtime feature** (legacy,
> coupled to the compiler). It is retained for compatibility and is the initial
> contract of the future official `kode-pg` package. See the
> [database architecture document](https://github.com/ecocee/Kode/blob/main/docs/database.md)
> and [ADR 0052](https://github.com/ecocee/Kode/blob/main/docs/adr/0052-database-support-architecture.md)
> for the migration plan. PostgreSQL connectivity will move out of the compiler
> and core runtime; the compiler itself stays database-independent.

Kode talks to PostgreSQL through the `pg` module. There is no ORM; queries use
the extended protocol with parameters.

## Status and roadmap

- **Implemented (built-in, legacy):** connection, exec, query with `$1`
  parameters, connection pooling, opportunistic TLS, SCRAM authentication,
  JSON result mapping.
- **Proposed (not implemented):** prepared statements, transactions and
  rollback, typed row mapping, forced TLS modes, `md5` authentication, `COPY`,
  binary format, notifications, cancellation, arrays and composite types as
  parameters, asynchronous execution, typed error variants.
- **Architecture:** the compiler and core runtime remain database-independent.
  PostgreSQL support belongs in the official, independently versioned `kode-pg`
  package. Other databases follow the same package pattern without
  compiler-specific changes.

## Connecting

```
url = "postgres://bench:bench@127.0.0.1:5432/app?sslmode=disable"
db = pg.connect(url)
```

`pg.connect` returns an `int` handle. The connection string is
`postgres://user:password@host:port/database?sslmode=disable`. Environment
variables `PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD`, `PGDATABASE` can be used
with `env()` for configuration.

## Queries

```
pg.exec(db, "create table t (id int primary key, name text)")
ins = pg.query(db, "insert into t values ($1, $2)", [json.int(1), json.string("asha")])
print(ins["command"].as_string(), ins["affected"].as_int())

rows = pg.query(db, "select id, name from t where id > $1", [json.int(0)])
for row in rows["rows"].as_list() {
    print(row["id"].as_int(), row["name"].as_string())
}
pg.close(db)
```

- `pg.exec` runs a simple query (one or more statements, the last result is
  returned).
- `pg.query` uses the extended protocol with `$1` parameters. A parameter is
  `json.null()`, a bool, an int, a float or a string, sent in PostgreSQL's text
  format.
- A result is a JSON object with `command` (`"SELECT"`, `"INSERT 0 1"`, ...),
  `columns` (`[string]`), `rows` (one object per row, keyed by column name) and
  `affected` (the row count from the command tag).
- A server error raises an `Error` whose message starts with the SQLSTATE, for
  example `42P01: relation "t" does not exist`, and the connection stays usable.
- `pg.close` closes a handle; calling it twice does nothing.

## Column types

| PostgreSQL type | Kode JSON type |
|---|---|
| bool | bool |
| int2, int4, int8, oid | int |
| float4, float8 | float |
| text, varchar, and all other types | string (as text) |
| NULL | json.null() |

Column values keep their type where JSON has one. Duplicate column names keep the
last value.

## Connection pooling

```
pool = pg.pool(url, 2, 10, 30000)
rows = pg.pool_query(pool, "select * from t where id = $1", [json.int(1)])
pg.pool_exec(pool, "insert into t values (1, 'hello')")

conn = pg.pool_connect(pool)
pg.exec(conn, "complex multi-statement operation")
pg.pool_release(conn)

pg.pool_close(pool)
```

- `pg.pool(url, min_connections, max_connections, idle_timeout_ms)` creates a
  connection pool.
- `pg.pool_connect(pool)` borrows a connection; `pg.pool_release(conn)` returns
  it.
- `pg.pool_query(pool, sql, params)` and `pg.pool_exec(pool, sql)` are
  convenience functions that handle connect/release automatically.
- `pg.pool_close(pool)` closes all connections in the pool.

## TLS

TLS is **opportunistic**: `sslmode=prefer` (the default) sends an SSLRequest and
upgrades when the server offers TLS, verified against the webpki roots and the
host name; `?sslmode=disable` skips it. `sslmode=require` and the `verify-*`
modes are rejected for now. Cleartext and `scram-sha-256` authentication work;
`md5` is rejected.

## Limitations

Not yet: `COPY`, binary format, notifications, cancellation, arrays or composite
types as parameters.

## Proposed API

The following are **proposed, not implemented**. They describe the target
surface of the future `kode-pg` package. Hypothetical syntax is marked as
proposed.

- **Transactions (proposed):**
  ```
  // proposed
  tx = pg.begin(conn)
  pg.exec_tx(tx, "insert into t values ($1)", [json.int(1)])
  pg.commit(tx)   // or pg.rollback(tx)
  ```
- **Typed row mapping (proposed):** map rows to classes or records by column
  name, with NULL handling.
- **Prepared statements (proposed):** reuse a parsed statement across calls.
- **Asynchronous execution (proposed):** non-blocking queries using
  `spawn`/`await` or channels, without changing the concurrency model.
- **Typed errors (proposed):** structured error variants and retryable-error
  classification.
- **Forced TLS modes (proposed):** `require`, `verify-ca`, `verify-full`.

For the full authoritative design, see
[docs/database.md](https://github.com/ecocee/Kode/blob/main/docs/database.md).