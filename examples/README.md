# Examples

Small programs, each about one idea. Every one runs from the repository root with
the compiler built (`cargo build --workspace`).

| Directory | What it holds |
| --- | --- |
| `basics/` | the first programs: hello, recursion, the language tour, classes |
| `data/` | CSV, JSON and text processing, plus the `ledger.csv` fixture |
| `concurrency/` | tasks, channels, fan-out and a job queue |
| `apps/` | complete command-line programs: a task store, bookkeeping, a scanner |
| `web/` | a JSON HTTP API |
| `db/` | a PostgreSQL client (needs a server) |

## Basics

| File | What it shows | Run it |
|---|---|---|
| `basics/hello.kode` | the smallest program | `kode run examples/basics/hello.kode` |
| `basics/tour.kode` | the whole language in one file: values, control flow, functions, generics, interfaces, collections, optionals, errors | `kode run examples/basics/tour.kode` |
| `basics/fib.kode` | recursion and a loop | `kode run examples/basics/fib.kode` |
| `basics/bank.kode` | classes, enums with `match`, maps, errors that leave state untouched | `kode run examples/basics/bank.kode` |
| `basics/const_fn.kode` | compile-time `const fn` functions in `const` declarations and at runtime | `kode run examples/basics/const_fn.kode` |
| `basics/ffi.kode` | calling C functions with `extern fn` | `kode run examples/basics/ffi.kode` |
| `basics/wasi.kode` | a small program for the `wasm32-wasi` target | `kode build --target wasm32-wasi examples/basics/wasi.kode -o wasi.wasm` |

## Data

| File | What it shows | Run it |
|---|---|---|
| `data/report.kode` | turning CSV text into a report: maps, `keys`, `sort`, string methods, printing a map | `kode run examples/data/report.kode` |
| `data/wordcount.kode` | a command-line tool: `args()`, `read_file`, error handling with `exit` | `kode run examples/data/wordcount.kode -- README.md` |
| `data/config.kode` | JSON config, an `env()` override, validation with error codes, `finally` | `kode run examples/data/config.kode` |

## Concurrency

| File | What it shows | Run it |
|---|---|---|
| `concurrency/pipeline.kode` | tasks and channels: fan out to three workers, collect and sort the results | `kode run examples/concurrency/pipeline.kode` |
| `concurrency/worker.kode` | a job queue: bounded workers, retries, per-job failure reporting, deterministic summary | `kode run examples/concurrency/worker.kode` |

## Applications

| File | What it shows | Run it |
|---|---|---|
| `apps/tasks.kode` | a JSON store on disk, `add`/`list`/`done`/`stats`, exit codes | `kode run examples/apps/tasks.kode -- /tmp/tasks.json add "buy milk"` |
| `apps/ledger.kode` | double-entry bookkeeping from CSV: validation, a trial balance in cents, exits 1 when it does not balance | `kode run examples/apps/ledger.kode -- examples/data/ledger.csv` |
| `apps/scan.kode` | a project scanner: `read_dir`, `is_file`, `is_dir`, ignore lists for generated directories and binary files, errors that skip a directory instead of stopping | `kode run examples/apps/scan.kode -- src` |
| `apps/mcp_echo.kode` | a JSON-RPC 2.0 / MCP-style tool handler with `initialize`, `tools/list`, `tools/call`, and inline tests | `kode run examples/apps/mcp_echo.kode` |

## Web and database

| File | What it shows | Run it |
|---|---|---|
| `web/api.kode` | a JSON HTTP API with `Router`, `Request` and `Response` | `kode run examples/web/api.kode -- 8080` |
| `db/postgres.kode` | a PostgreSQL client: `pg.connect`, parameters, typed rows, NULLs, transactions, a caught error | needs a server, see the file's header |

`web/api.kode` keeps running until you stop it (`Ctrl+C`). The others print and
exit. `apps/tasks.kode`, `apps/ledger.kode` and `concurrency/worker.kode` are
applications rather than snippets, and the conformance suite runs them on every
platform: it drives the task tracker through add/list/done against a temporary
store and compares the ledger and worker output line for line.

`db/postgres.kode` expects PostgreSQL on `127.0.0.1:55432` (the benchmark suite's
container: `docker compose -f benchmarks/database/docker-compose.yml up -d postgres`).
The client speaks plain TCP, so the URL carries `?sslmode=disable`; see ADR 0033.

Notes that save time:

- A Kode program's entry point is its **top-level code**, not a `fn main()`. A file
  that defines `main` and nothing else does nothing.
- Add `-- a b` after the file to pass program arguments: `args()` is `["a", "b"]`.
- `print(xs)` and `"${xs}"` show lists and maps (`[1, 2]`, `{"name": "Asha"}`); see
  `docs/adr/0031-printing-collections.md`.
- `kode fmt examples` keeps these files in the project's style.
- `kode doc examples -o /tmp/api-docs` generates an HTML reference from `pub` items.
