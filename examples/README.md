# Examples

Small programs, each about one idea. Every one runs from the repository root with
the compiler built (`cargo build --workspace`).

| File | What it shows | Run it |
|---|---|---|
| `hello.kode` | the smallest program | `kode run examples/hello.kode` |
| `tour.kode` | the whole language in one file: values, control flow, functions, generics, interfaces, collections, optionals, errors | `kode run examples/tour.kode` |
| `fib.kode` | recursion and a loop | `kode run examples/fib.kode` |
| `bank.kode` | classes, enums with `match`, maps, errors that leave state untouched | `kode run examples/bank.kode` |
| `report.kode` | turning CSV text into a report: maps, `keys`, `sort`, string methods, printing a map | `kode run examples/report.kode` |
| `wordcount.kode` | a command-line tool: `args()`, `read_file`, error handling with `exit` | `kode run examples/wordcount.kode -- README.md` |
| `pipeline.kode` | tasks and channels: fan out to three workers, collect and sort the results | `kode run examples/pipeline.kode` |
| `config.kode` | JSON config, an `env()` override, validation with error codes, `finally` | `kode run examples/config.kode` |
| `tasks.kode` | a real CLI application: a JSON store on disk, `add`/`list`/`done`/`stats`, exit codes | `kode run examples/tasks.kode -- /tmp/tasks.json add "buy milk"` |
| `ledger.kode` | double-entry bookkeeping from CSV: validation, a trial balance in cents, exits 1 when it does not balance | `kode run examples/ledger.kode -- examples/data/ledger.csv` |
| `worker.kode` | a job queue: bounded workers, retries, per-job failure reporting, deterministic summary | `kode run examples/worker.kode` |
| `scan.kode` | a project scanner: `read_dir`, `is_file`, `is_dir`, ignore lists for generated directories and binary files, errors that skip a directory instead of stopping | `kode run examples/scan.kode -- src` |
| `api.kode` | a JSON HTTP API with `Router`, `Request` and `Response` | `kode run examples/api.kode -- 8080` |
| `db/postgres.kode` | a PostgreSQL client: `pg.connect`, parameters, typed rows, NULLs, transactions, a caught error | needs a server, see the file's header |

`api.kode` keeps running until you stop it (`Ctrl+C`). The others print and exit.
`tasks.kode`, `ledger.kode` and `worker.kode` are applications rather than
snippets, and the conformance suite runs them on every platform: it drives the
task tracker through add/list/done against a temporary store and compares the
ledger and worker output line for line.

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
