# Standard-library boundaries

Kode has five kinds of library code. Each has one job. Do not blur them.

| Kind | Lives in | Example | Changes with |
| --- | --- | --- | --- |
| Compiler intrinsic | `crates/kode-sema/src/builtins.rs` | `print`, `len`, `StringBuilder`, `channel`, `assert` | The language and its ADRs |
| Runtime function | `crates/kode-rt/src/` + `crates/kode-sema/src/std_fns.rs` | `read_file`, `json_parse`, `math_sqrt`, `pg_query` | The runtime ABI |
| Native library | a dependency of `kode-rt` | `rustls`, the C library | A third-party notice and a size budget |
| Kode-source module | `std/` (ADR 0056) | `std/math`, `std/strings` | The language and the package rules |
| Package | a folder with `kode.toml` | a user's `utils` | Its own maintainer |

## Rules

1. **A compiler intrinsic is part of the language.** It needs an ADR, a stable
   error code, and a test in the language conformance suite.
2. **A runtime function is a primitive.** It has one `extern "C"` symbol, one
   row in `std_fns.rs`, and a test. It does not call back into Kode source.
3. **A native library stays behind a runtime function.** The compiler never
   links it, and `kode-rt` does not expose its types in the Kode API.
4. **A Kode-source module is API composition.** It may call runtime functions and
   other Kode modules. It may not own memory or make OS calls directly when a
   primitive already exists.
5. **A package is user code.** It uses the same import rules as any program. It
   is never embedded in the compiler.

## What the standard library is today

The standard library has two layers.

1. **Runtime functions and aliases.** `json`, `http`, `pg`, `fs`, `time` and
   `math` are compiler-recognised aliases in `crates/kode-sema/src/modules.rs`;
   each one points at a row in `crates/kode-sema/src/std_fns.rs`. This layer
   keeps every existing program working.
2. **Kode-source modules.** `std/math.kode`, `std/strings.kode` and
   `std/collections.kode` compose those primitives in ordinary Kode source. The
   compiler embeds them (`crates/kode-cli/src/std_sources.rs`, ADR 0056), so
   `import "std/math"` works without the repository on disk.

| Module | Source | Status |
| --- | --- | --- |
| `std/math` | `std/math.kode` | Kode source |
| `std/strings` | `std/strings.kode` | Kode source; byte-based and ASCII-only where documented |
| `std/collections` | `std/collections.kode` | Kode source; `[int]` until free functions are generic |
| `std/json` | `std/json.kode` | Kode source |
| `std/time` | `std/time.kode` | Kode source |
| `std/http` | `std/http.kode` | Kode source |
| `std/fs` | `std/fs.kode` | Kode source |
| `std/process` | `std/process.kode` | Kode source |
| `std/encoding` | `std/encoding.kode` | Kode source |
| `std/test` | `std/test.kode` | Kode source |
| `std/json`, `std/time`, `std/http` | created | Composition helpers over the runtime primitives (see `std/`) |
| `std/fs`, `std/process` | created | Composition helpers over file and process primitives |
| networking, TLS, PostgreSQL | `crates/kode-rt/src/net/`, `src/pg/` | Native; resource ownership keeps them out of Kode source |

A module is called "Kode" only when its behavior is in `.kode` source. A thin
wrapper says it wraps a Rust primitive, and the table above does not list one as
a module.

## Database boundary

PostgreSQL is a runtime primitive (`crates/kode-rt/src/pg*.rs`) with aliases in
`modules.rs`. It must not enter the compiler as a dependency. The long-term
package is `kode-pg`, described in `docs/database.md` and ADR 0052 on the open
PR #38. Until that merges, this page is the boundary statement for `main`.

## Adding a function

1. Decide which kind it is.
2. Add a test first.
3. Add the signature row and the runtime symbol, or the `.kode` module.
4. Update `docs/reference/spec/13-stdlib.md` and `docs/reference/errors/index.md` if an error code is
   involved.
5. Keep the runtime ABI unchanged unless an ADR says otherwise.
