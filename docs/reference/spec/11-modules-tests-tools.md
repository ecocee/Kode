# 11. Modules, tests and tools

## Imports

An import names a file in quotes:

```kode skip
import "./util"
import "../lib/text" as text
from "./models" import User, Account
```

- The path is relative to the file that writes it unless it starts without `./`
  or `../` and the file belongs to a package (see below).
- `.kode` is added when the path has no extension.
- A file is read once, however many modules import it. A cycle is `E0402`.
- A module may not contain top-level statements (`E0403`).
- Imported files join one program-wide namespace (ADR 0011). `import "x" as y`
  adds the qualifier `y`; `from "x" import a` makes `a` reachable if it is
  `pub` (`E0405`, `E0411`). Aliases may not repeat (`E0408`) or hide another
  declaration (`E0409`).
- `pub` gates qualified access and `from` imports. It does not yet hide a name
  from the shared namespace; that needs module-local scopes and is a later
  milestone (ADR 0022).

## Packages

A package is a folder with a `kode.toml`. The compiler uses the nearest manifest
above the entry file:

```toml
[package]
name = "shop"
version = "0.1.0"
root = "src"
kode = "0.3"

[dependencies]
utils = { path = "../utils" }
shared = { git = "https://example.com/shared.git", rev = "<40-hex commit>" }
pricing = { registry = "https://packages.example.com", version = "0.1.0" }
```

- A bare import is relative to `root`: `import "models/user"` reads
  `<root>/models/user.kode`.
- A `./` or `../` import stays relative to the file.
- `import "utils/util"` resolves inside the dependency named `utils` when the
  package has that dependency.
- A dependency has exactly one source: `path`, `git` + `rev`, or `registry` +
  `version`. The Git `rev` is a full commit id; branches and tags are rejected.
  Git checkouts use the package cache and are verified against the pinned clean
  commit. Registry archives are verified against the metadata `sha256` and
  extracted into the same cache.
- `kode.lock` records the resolved paths, or `source = "git+..."` and `rev`, or
  `source = "registry+..."` and `checksum`, and should be committed. `kode
  install` rewrites it; `kode install --check` reports a stale lock.

The full package rules and limits are in [packages.md](../../guides/packages.md).

## Standard-library namespaces

The library is reached through names that the compiler resolves statically:
`json.parse`, `http.get`, `fs.read`, `time.now_ms`, `math.sqrt` and `pg.query`.
These names are not imported and have no runtime module object (ADR 0020). A
local variable with the same name shadows the namespace.

The native functions behind these names are listed in chapter 13.

## Tests

A test is a declaration:

```kode
test "addition" {
    assert(1 + 1 == 2)
}
```

`kode test file.kode` runs every test in the file. A failing `assert` reports the
test name and exits non-zero. A test may use the same code as a normal program.

## Tools

| Command | Does |
| --- | --- |
| `kode run file.kode` | compile and run |
| `kode build file.kode` | write an executable |
| `kode check file.kode` | type-check; `--format=json` for editors; content-addressed diagnostics cache, selective rechecking, and `--no-cache` opt-out |
| `kode fmt path` | format; `--check` reports without writing |
| `kode test file.kode` | run `test` blocks |
| `kode explain E0301` | explain an error code |
| `kode doctor` | report the toolchain, packages and runtime state |
| `kode doc path -o dir` | generate an HTML reference for `pub` items |
| `kode mir file.kode` | print the MIR the compiler produced |
| `kode tokens`, `kode ast` | print lexer and parser dumps |
| `kode target list` | show build targets |
| `kode lsp` | start the language server |

Formatting changes whitespace only (ADR 0016). Diagnostics have stable codes;
chapter 13 and `docs/reference/errors/index.md` list them.
