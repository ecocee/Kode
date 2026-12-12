# 13. Standard library (v0.3)

All of these are runtime functions listed in one table (`crates/kode-sema/src/std_fns.rs`).
Adding one means one table row and one `extern "C"` function in `crates/kode-rt/src/std_fns.rs`.

| Console | |
|---|---|
| `print(...)` | write values to stdout, separated by spaces, then a newline |
| `stderr(...)` | the same, on stderr: for diagnostics (ADR 0045) |

`print` and `stderr` take the same arguments and apply the same rules; only the
stream differs. Values that cannot be printed are `E0203`.

| Building text | |
|---|---|
| `StringBuilder()` | a growable text buffer (ADR 0044); not printable |
| `sb.push(s)` | append a string (E0208 if `s` is not a string) |
| `sb.build()` | the text so far as a new `string`; the builder stays usable |

Building text with `+` copies everything written so far on every append. When a
loop appends many pieces, push them into a builder and call `build()` once.

| Byte buffers | |
|---|---|
| `bytes(n)` | a buffer of `n` zero bytes (ADR 0043); not printable |
| `b.size()` | number of bytes |
| `b.get(i)` | byte at `i` as an int, 0..=255; bounds-checked |
| `b.set(i, v)` | store one byte; the index is checked and `v` must be 0..=255 |

| Strings | |
|---|---|
| `s.size()` | bytes (`len(s)` counts characters) |
| `s.byte_at(i)` | byte at position `i` |
| `s.slice(a, b)` | bytes `a` to `b` (error if not on a character boundary) |
| `s.contains(t)` `s.starts_with(t)` `s.ends_with(t)` | bool |
| `s.find(t)` | position or -1 |
| `s.upper()` `s.lower()` `s.trim()` | new string |
| `s.replace(a, b)` `s.repeat(n)` | new string |
| `s.split(sep)` | `[string]` |
| `s.lines()` | `[string]`, split on `\n` with any trailing `\r` removed |
| `s.char_at(i)` | one character (not byte); raises an error when out of range |
| `s.is_empty()` | bool |
| `s.count(sub)` | non-overlapping occurrences |
| `s.to_int()` `s.to_float()` | raise an error if the text is not a number |
| `chr(n)` | the character with that code; raises an error unless `0 <= n <= 1114111` and `n` is not a surrogate |

| Lists and maps | |
|---|---|
| `xs.sort()` | for `[int]`, `[float]`, `[string]` |
| `xs.pop()` `xs.clear()` `xs.reverse()` | not for `[bool]` |
| `xs.contains(v)` `xs.index_of(v)` | for `[int]`, `[float]`, `[string]`; `index_of` is -1 when missing |
| `xs.insert(i, v)` `xs.remove_at(i)` | raise an error when the index is out of range |
| `xs.first()` `xs.last()` | the item, or a catchable error on an empty list |
| `words.join(sep)` | for `[string]` |
| `m.remove(key)` | |
| `m.values()` | `[T]` in insertion order |

| Files, program, time | |
|---|---|
| `read_file(path)` `write_file(path, text)` | raise an error on failure |
| `read_dir(path)` | `[string]`: every entry of the directory as a full path, sorted; raises an error when the directory cannot be read |
| `is_file(path)` `is_dir(path)` | `bool`; a path that does not exist, and a symbolic link, are neither |
| `args()` | program arguments: `kode run app.kode -- a b` gives `["a", "b"]` |
| `env(name)` | `string?` |
| `exit(code)` | |
| `sleep(ms)` `now_ms()` | |
| `exec(program, args, cwd)` | runs a program without a shell and returns `ProcessResult { code, stdout, stderr }`; an empty `cwd` inherits the current directory. A program that cannot start raises an error; a non-zero exit is a `code`, not an error. |

Directory traversal is one level at a time: `read_dir` lists the entries of one
directory, and a program calls it again for each directory it wants to enter, so it
decides where to stop. `is_file` and `is_dir` read the path without following a
symbolic link, so a scan cannot loop on a link that points at its own parent.

```
fn walk(dir: string) {
    for path in read_dir(dir) {
        if is_dir(path) {
            walk(path)
        } else if is_file(path) {
            print(path)
        }
    }
}
```

See `examples/apps/scan.kode` for a scanner that skips generated directories and
binary files before it descends.

## Modules

The library is also reachable with Python-style names:

```
data = json.parse(text)
print(json.stringify(data))

print(math.sqrt(2.0), math.pi, math.floor(2.9))
now = time.now_ms()
text = fs.read("notes.txt")
for entry in fs.read_dir("src") { print(entry) }
res = http.get("http://localhost:8080/hello")
```

| Module | Functions |
|---|---|
| `json` | `parse`, `stringify`, `object`, `null`, `bool`, `int`, `float`, `string`, `list`, `map` |
| `http` | `get`, `post`, `request` |
| `fs` | `read`, `write` |
| `time` | `now_ms`, `sleep` |
| `math` | `sqrt`, `abs`, `floor`, `ceil`, `round`, `pow`, `min`, `max`, `sin`, `cos`, `tan`, `log`, `exp`; constants `pi` and `e` |

`math.min` and `math.max` take two floats. `floor`, `ceil` and `round` return floats, like
Python. A variable with the same name shadows a module.

## Kode-source modules

Some of the library is ordinary Kode source under `std/` (ADR 0056). Import it
with the normal path form; there is no new syntax:

```
import "std/math"
print(clamp(5.0, 0.0, 3.0))       // 3.0

import "std/strings" as text
print(text.pad_left("7", 3, "0")) // 007
```

A `std/` import resolves from the compiler's embedded copy before the disk, so a
program does not need the repository. A relative `./std/...` still means a folder
next to the importing file, and a package cannot shadow the embedded module.

| Module | Kode-source functions | Native functions it uses |
|---|---|---|
| `std/math` | `clamp`, `clamp_int`, `lerp`, `lerp_clamped`, `smoothstep`, `remap`, `sign`, `sign_int`, `is_even`, `is_odd`, `is_positive`, `is_negative`, `is_zero`, `abs_int`, `min_int`, `max_int`, `min_float`, `max_float`, `gcd`, `lcm`, `gcd_list`, `lcm_list`, `sum_int`, `product_int`, `product_float`, `factorial`, `pow_int`, `in_range`, `in_range_int`, `hypot`, `degrees`, `radians`, `round_to`, `ceil_to`, `floor_to` | none directly |
| `std/strings` | `pad_left`, `pad_right`, `center`, `capitalize`, `title_case`, `is_blank`, `truncate`, `truncate_with`, `join`, `split_lines`, `split`, `reverse`, `contains_substring`, `starts_with`, `ends_with`, `find_index`, `count_occurrences`, `replace_all`, `remove_prefix`, `remove_suffix`, `ensure_prefix`, `ensure_suffix`, `repeat`, `left`, `right`, `substring`, `to_upper`, `to_lower`, `trim`, `word_count`, `is_alpha`, `is_digit`, `is_alnum`, `to_int_or`, `to_float_or`, `parse_int`, `parse_float` | string methods (`size`, `slice`, `repeat`, `lines`, ...) |
| `std/collections` | `sum`, `sum_float`, `product`, `min_of`, `max_of`, `min_of_float`, `max_of_float`, `average`, `average_float`, `reversed`, `reversed_float`, `reversed_str`, `unique`, `unique_str`, `count_of`, `count_of_str`, `flatten`, `flatten_str`, `contains`, `contains_str`, `index_of`, `index_of_str`, `first`, `last`, `first_str`, `last_str`, `take`, `take_str`, `drop`, `drop_str`, `slice`, `slice_str`, `chunk`, `zip`, `zip_str`, `map_int`, `map_float`, `map_str`, `filter_int`, `filter_str`, `reduce_int`, `reduce_str`, `any_int`, `all_int`, `find_int`, `find_str`, `partition_int`, `sort_copy`, `sort_copy_str`, `sort_desc`, `range`, `range_step` | list methods (`len`, `add`, `contains`) |
| `std/json` | `parse`, `stringify`, `pretty`, `null`, `bool`, `list`, `object`, `map`, `is_null`, `is_bool`, `is_int`, `is_float`, `is_string`, `is_list`, `is_map`, `get_value`, `get_path`, `get_int`, `get_float`, `get_string`, `get_bool`, `get_list`, `get_map`, `has_key`, `keys_of`, `len_of`, `require`, `merge`, `from_map` | `json_parse`, `json_encode`, `json_null`, `json_bool`, `json_obj`, `json_map`, `json_list` and the `Json` methods |
| `std/time` | `sleep_ms`, `sleep_seconds`, `elapsed_ms`, `elapsed_ns`, `elapsed_seconds`, `format_ms`, `format_duration`, `measure_ms`, `benchmark_ms`, `is_timeout`, `deadline_ms`, `is_past_deadline`, `remaining_ms`, `Stopwatch`, `pad_int` | `sleep`, `now_ms`, `now_ns` |
| `std/http` | `request`, `fetch`, `fetch_with`, `post`, `post_with`, `put`, `patch`, `delete`, `head`, `options`, `query`, `query_json`, `post_json`, `put_json`, `patch_json`, `get_json`, `request_json`, `with_header`, `with_accept`, `with_content_type`, `bearer`, `basic_auth`, `empty_headers`, `query_url`, `url_encode`, `form_encode`, `form_body`, `hex_byte`, `status`, `body`, `header`, `header_or`, `content_type`, `text`, `is_success`, `is_redirect`, `is_client_error`, `is_server_error`, `ensure_ok`, `expect_status`, `parse_response`, `status_text`, `valid_method_token`, `is_safe_method`, `is_idempotent_method`, `method_allows_body`, `retry_get`, `retry_request`, `retry_request_if`, `text_response`, `text_response_with_status`, `json_response`, `json_response_with_status`, `status_response`, `not_found`, `bad_request`, `unauthorized`, `forbidden`, `internal_error`, `no_content` | `http_get`, `http_post`, `http_request` and the `HttpResponse`/`Response` types |
| `std/fs` | `read_text`, `write_text`, `append`, `is_file_path`, `is_dir_path`, `exists`, `list_dir`, `read_lines`, `write_lines`, `write_lines_default`, `copy_file`, `move_file`, `basename`, `dirname`, `extension`, `stem`, `join_path`, `join_paths`, `normalize`, `is_absolute`, `change_extension`, `ensure_dir`, `file_size_text`, `is_empty_file`, `read_text_or`, `write_if_missing` | `read_file`, `write_file`, `read_dir`, `is_file`, `is_dir` |
| `std/process` | `run`, `run_in`, `succeeded`, `failed`, `output`, `stdout_of`, `stderr_of`, `code_of`, `run_checked`, `run_checked_in`, `run_or`, `command_exists`, `lines`, `env_or`, `env_int`, `env_bool`, `env_list`, `require_env` | `exec`, `env` |
| `std/encoding` | `hex_encode`, `hex_decode`, `hex_value`, `base64_encode`, `base64_decode`, `base64_index`, `url_decode`, `utf8_decode` | byte access (`byte_at`, `char_at`) |
| `std/test` | `assert_true`, `assert_false`, `assert_eq_int`, `assert_eq_float`, `assert_eq_str`, `assert_ne_int`, `assert_ne_str`, `assert_contains`, `assert_starts_with`, `assert_ends_with`, `fail` | `throw` |

These are the modules that compose behavior.

- PostgreSQL stays native and belongs to the separate `kode-pg` package (ADR 0052).
  TLS and other OS-resource code stay native per rule 4 of
  `docs/architecture/stdlib-boundaries.md`.

Limitations:
- `std/fs.move_file` and `std/fs.ensure_dir` are best-effort because the runtime
  has no delete or mkdir primitive.
- `std/http` has no configurable timeout (fixed 30s), redirect following, or
  pagination helpers; transport failures raise, HTTP error responses return.
- `std/json.pretty` produces indented output; `std/process.command_exists` runs
  the program with no arguments.

Limitations of the current language show up in the modules: free functions cannot
be generic yet, so `std/collections` takes `[int]`; and `s.slice` is byte-based,
so `std/strings` pads and truncates bytes and documents ASCII-only helpers. The
module files state this at the top.

## Release files and installers

A release is published from a tag and produces a binary per platform plus notes
(see `docs/operations/releasing.md`). The release workflow produces a tarball plus a native
installer for each platform: a `.deb` on Linux, a `.dmg` disk image on macOS, and
a `.zip` plus a standalone `.exe` on Windows. Downloads are checksummed.

## Web server

```
fn handle(method: string, path: string, body: string) -> string {
    if path == "/hello" { return "Hello from Kode" }
    throw Error(message: "not found", code: 404)
}

serve(8080, handle)
```

`serve(port, handler)` runs an HTTP/1.1 server with keep-alive on a pool of threads. The handler
receives the method, the path (with the query) and the body, and returns the response text
(JSON is detected when it starts with `{` or `[`). An error with a `code` from 400 to 599 becomes
that status; any other error is a 500. Try it: `kode run tests/integration/http/server.kode -- 8080`
and `curl localhost:8080/hello`.

For an API, `Router()` with `Request` and `Response` reads like Express or FastAPI:

```
fn get_user(req: Request) -> Response {
    user = json_obj()
    user["id"] = json_int(req.params["id"].to_int())
    user["name"] = json_string("Asha")
    return Response.json(json_map(user))
}

fn create_user(req: Request) -> Response {
    doc = req.json()
    return Response(status: 201, body: doc.encode(), content_type: "application/json")
}

routes = Router()
routes.get("/users/:id", get_user)
routes.post("/users", create_user)
serve(8080, routes)
```

`routes.get`, `post`, `put`, `patch` and `delete` take a path and the name of a function
`fn name(req: Request) -> Response`. A pattern matches one segment with `:name` and the rest
with `*name`; captured values are in `req.params`. `Request` has `method`, `path`, `params`,
`query`, `headers` (names lowercased) and `body`, plus `req.json()`, which parses the body and
raises a catchable error when it is not JSON.

### TLS

```kode
serve_tls(8443, "server.der", "server-key.der", routes)
```

`serve_tls(port, certificate, private_key, handler)` is `serve` over HTTPS; the last argument is
a handler function or a `Router`, exactly as above. Both files are **DER, not PEM**:

```
openssl x509 -in server.crt -outform der -out server.der
openssl pkcs8 -topk8 -nocrypt -in server.key -outform der -out server-key.der
```

The server uses rustls, like the client. A TLS server runs one thread per connection (the
handshake runs there, with a 5-second timeout) instead of the epoll loop that plaintext `serve`
uses, so memory grows with open connections. Certificates are read once at startup, so rotating
one means restarting the server. See ADR 0034.

`Response` has `status`, `body` and `content_type`. Build one with `Response.json(value)`,
`Response.text(text)`, `response(status, body, content_type)` or
`Response(status: ..., body: ..., content_type: ...)`; an empty content type is inferred from
the body. Unknown paths answer 404, and a known path with the wrong method answers 405. An
uncaught error answers with its `code` (400 to 599) or 500, as with the plain handler.
`json_obj()` returns an empty `{string: Json}` to fill key by key. Query and captured path
values are not percent-decoded yet.

Try it: `kode run examples/web/api.kode -- 8080`, then `curl localhost:8080/users/7`.

## JSON

```
doc = json_parse("{\"name\":\"Asha\",\"tags\":[\"ai\"]}")
print(doc["name"].as_string())
print(doc["tags"][0].as_string())
print(doc["tags"].len())
print(doc.encode())

out = json_map({
    "id": json_int(1),
    "tags": json_list([json_string("a"), json_string("b")]),
    "ok": json_bool(true),
    "none": json_null()
})
```

`json_parse(text)` returns a `Json` value and raises an error for invalid JSON. A `Json` value is
immutable and has a `kind: JsonKind` field (`Null`, `Bool`, `Int`, `Float`, `Str`, `List`, `Map`)
plus these methods: `is_null()`, `as_bool()`, `as_int()`, `as_float()`, `as_string()`, `as_list()`,
`as_map()`, `len()`, `has(key)` and `encode()`. An accessor raises an error when the value has a
different kind. `j["key"]` and `j[i]` read a child and raise an error when it is missing.

Build values with `json_null()`, `json_bool(b)`, `json_int(i)`, `json_float(f)`, `json_string(s)`,
`json_list([Json])` and `json_map({string: Json})`. Maps keep insertion order, so `encode()` output
is predictable. Integers must fit in `int`; floats must be finite. Nesting is limited to 256 levels.

## HTTP client

```
r = http_get("http://localhost:8080/hello")
print(r.status, r.headers["content-type"], r.body)

r = http_post("http://localhost:8080/users", "{\"name\":\"Asha\"}", "application/json")
r = http_request("DELETE", "http://localhost:8080/users/1", {}, "")
```

`HttpResponse` has `status: int`, `body: string` and `headers: {string: string}` (names lowercased).
Responses with `Content-Length` or chunked transfer encoding are supported. The client sends
`Connection: close`, waits up to 30 seconds, limits a body to 64 MiB, and does not follow redirects.
`https://` is supported: the certificate is verified against the webpki root store and the host
name, and a failed handshake raises an error naming the host.

Not yet: redirects, custom CAs and client certificates.

## PostgreSQL

> Status: the `pg` module is currently a built-in runtime feature (legacy,
coupled to the compiler). It is documented as the initial contract of the
future `kode-pg` package; see `docs/database.md` for the migration plan and
proposed API. No compiler or runtime changes are made by that plan.

```kode
url = "postgres://bench:bench@127.0.0.1:5432/app?sslmode=disable"
db = pg.connect(url)

pg.exec(db, "create table t (id int primary key, name text)")
ins = pg.query(db, "insert into t values ($1, $2)", [json.int(1), json.string("asha")])
print(ins["command"].as_string(), ins["affected"].as_int())

rows = pg.query(db, "select id, name from t where id > $1", [json.int(0)])
for row in rows["rows"].as_list() {
    print(row["id"].as_int(), row["name"].as_string())
}
pg.close(db)
```

### Basic usage

`pg.connect` returns an `int` handle; `pg.exec` runs a simple query (one or more statements, the
last result is returned); `pg.query` uses the extended protocol with `$1` parameters. A parameter
is `json.null()`, a bool, an int, a float or a string, sent in PostgreSQL's text format. A result is
a JSON object with `command` (`"SELECT"`, `"INSERT 0 1"`, ...), `columns` (`[string]`), `rows`
(one object per row, keyed by column name) and `affected` (the row count from the command tag).

Column values keep their type where JSON has one: `bool`, `int2`/`int4`/`int8`/`oid` and
`float4`/`float8` arrive as `bool`, `int` and `float`; NULL is `json.null()`; every other type
(`numeric`, `uuid`, `timestamp`, `bytea`, arrays) arrives as the text PostgreSQL sent, so nothing
loses precision. Duplicate column names keep the last value. A server error raises an `Error`
whose message starts with the SQLSTATE, for example `42P01: relation "t" does not exist`, and the
connection stays usable. `pg.close` closes a handle; calling it twice does nothing.

### Connection pooling

```kode
// Create a pool with min 2, max 10 connections, 30s idle timeout
pool = pg.pool(url, 2, 10, 30000)

// Use pool_query - automatically gets a connection, runs query, returns connection
rows = pg.pool_query(pool, "select * from t where id = $1", [json.int(1)])

// Or use pool_exec for statements without parameters
pg.pool_exec(pool, "insert into t values (1, 'hello')")

// For explicit control, borrow a connection manually
conn = pg.pool_connect(pool)
pg.exec(conn, "complex multi-statement operation")
pg.pool_release(conn)

// Close the pool when done (closes all connections)
pg.pool_close(pool)
```

`pg.pool(url, min_connections, max_connections, idle_timeout_ms)` creates a connection pool.
`pg.pool_connect(pool)` borrows a connection from the pool; `pg.pool_release(conn)` returns it.
`pg.pool_query(pool, sql, params)` and `pg.pool_exec(pool, sql)` are convenience functions that
handle connect/release automatically. `pg.pool_close(pool)` closes all connections in the pool.

### Configuration

The connection string is `postgres://user:password@host:port/database?sslmode=disable`.
Environment variables `PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD`, `PGDATABASE` can be used
with `env()` for configuration.

### Supported types

| PostgreSQL type | Kode JSON type |
|---|---|
| bool | bool |
| int2, int4, int8, oid | int |
| float4, float8 | float |
| text, varchar, and all other types | string (as text) |
| NULL | json.null() |

### Limitations

TLS is **opportunistic**: `sslmode=prefer` (the default) sends an SSLRequest and upgrades when the
server offers TLS, verified against the webpki roots and the host name; `?sslmode=disable` skips
it. `sslmode=require` and the `verify-*` modes are rejected for now (the default already upgrades
when it can, and cannot be forced). Cleartext and `scram-sha-256` authentication work; `md5` is
rejected. Not yet: `COPY`, binary format, notifications, cancellation, arrays or composite types
as parameters. Connection pooling is supported via `pg.pool`.
