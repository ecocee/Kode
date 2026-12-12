# kode-rt

The runtime library linked into every compiled Kode program. Compiled code calls
`extern "C"` functions; nothing here is a Kode module.

## Subsystems

| Directory | Files | Responsibility | Depends on |
| --- | --- | --- | --- |
| `src/core/` | `object`, `error` | object header, reference counting, allocation, weak references, leak counter, `throw`/`catch` | text, collections, net (channel/task for object layout) |
| `src/text/` | `string`, `buffer`, `repr`, `base64`, `sha256`, `std_fns` | the string and byte-buffer types, text formatting, encodings, the builtin dispatch table | core, collections, json, system |
| `src/collections/` | `list`, `map` | the built-in list and map | core, text |
| `src/json/` | `value`, `json_parse` | dynamic JSON values, builder, parser, encoder | core, text, collections |
| `src/net/` | `channel`, `task`, `http`, `http_wire`, `http_client`, `tls`, `router` | channels, spawn/await, HTTP server and client, request parsing, TLS, the router API | core, text, collections, json, system |
| `src/pg/` | `client`, `pg_message`, `pg_scram`, `pg_url`, `pg_wire` | PostgreSQL protocol, SCRAM, URL parsing, wire format, connection pool | core, text, net (TLS) |
| `src/system/` | `process`, `clock_time`, `math`, `io` | process spawning, clock and `now_ns`, math, stdout/stderr | core, text |

ADR 0054 asks `core/` to depend on nothing else. The current code does not meet
that yet: `object.rs` dispatches on every heap kind, so it names the string,
list, map, buffer, channel and task types. The table records the real edges
instead of claiming a boundary the code does not have. Splitting the object
header from the type dispatch is the work that would make the rule true.

`text/std_fns.rs` is the builtin dispatch table, not a text-only module. It
holds the `STD` table the compiler and the interpreter read, and it reaches
strings, lists, files, clocks and processes. It lives in `text/` because most of
its entries format or parse text.

## ABI

Every exported symbol keeps its name and signature across these moves. The
surface is:

- 57 `pub extern "C" fn kode_*` functions across the subsystems;
- `kode_rt_abi_0006`, the ABI marker the compiler checks;
- `KODE_RT_LAYOUT`, the object-layout tag the linker reads from the archive;
- `kode_rt_finish`, the leak check at exit.

`crates/kode-rt/tests/` links the archive and calls those symbols. The
conformance suite links the archive into every `tests/run-pass` program, so a
missing or renamed symbol fails the build, not a unit test.

Changing a signature or an object layout is an ABI change: bump the marker and
`RT_ABI` in `crates/kode-cli/src/doctor.rs`, and update `kode-target`'s
`LAYOUT_TAG` when the layout changes.

## Tests

```sh
cargo test -p kode-rt
```

The unit tests sit next to the code they cover. External tests that link the
archive are in `crates/kode-rt/tests/`.
