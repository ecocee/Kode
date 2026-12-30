# Getting started

This walks from an empty machine to a running HTTP service and a release binary
you can copy to a server. Every command below was run against `kode 0.3.18` on
macOS arm64 while writing the page; the outputs are the ones it printed.

If you would rather read the language first, the [cheat sheet](../reference/cheatsheet.md) is
one page and the [tour](../../examples/basics/tour.kode) is one program.

## 1. Install

**macOS or Linux**

```bash
curl -fsSL https://raw.githubusercontent.com/ecocee/Kode/main/setup.sh | sh
```

**Windows** (MinGW-w64, unsigned)

```powershell
irm https://raw.githubusercontent.com/ecocee/Kode/main/setup.ps1 | iex
```

The setup scripts install the compiler, install `clang`, and finish by running
`kode doctor`. If you already have `clang` and a C linker, `install.sh` installs
just the compiler. Pin a version with `--version 0.3.18`, upgrade with
`--update`. Paths, checksums and offline installs are in
[install.md](install.md).

Windows builds and runs via MinGW-w64 (`Kode-Setup.exe` or PowerShell). Binaries are
unsigned, so SmartScreen will warn the first time. See [windows.md](../reference/windows.md)
for supported tools and known limits.

**From source** instead:

```bash
git clone https://github.com/ecocee/Kode.git
cd Kode
cargo build --release -p kode-cli
export PATH="$PWD/target/release:$PATH"
```

Building the compiler needs Rust 1.91 or newer. Kode programs need `clang` 15 or
newer and a C linker (`cc`, `gcc`, or MinGW-w64 `gcc` on Windows).

## 2. Check the toolchain

```console
$ kode doctor
kode 0.3.18 — toolchain check
ok  compiler  kode 0.3.18
ok    target  macos-aarch64 (arm64-apple-macosx11.0.0)
ok   backend  clang (system): Apple clang version 21.0.0
ok    linker  cc (system): Apple clang version 21.0.0
ok   runtime  core+net 8562 KB embedded, ABI 0006 and layout list-v1 verified
ok   compile  compiled and linked a test program
ok   package  no kode.toml here (fine for a single file)
```

`kode doctor` builds and links a small program, so `ok compile` is the line that
matters: if it fails, the toolchain is the problem, not your code.

## 3. Create a project

```console
$ kode new shop
created package `shop` -> /home/you/shop/kode.toml
next: cd shop && kode run src/main.kode
```

The layout is two files:

```
shop/
├── kode.toml
└── src/
    └── main.kode
```

`kode.toml` names the package, its version, and the folder that bare imports
resolve from:

```toml
[package]
name = "shop"
version = "0.1.0"
root = "src"
kode = "0.3"
```

`kode = "0.3"` is the minimum compiler version the package needs; `kode doctor`
reports a package whose requirement this compiler does not meet.

One thing to know before writing anything: **a Kode program's entry point is its
top-level code, not a `fn main()`**. A file that defines `main` and never calls
it does nothing.

## 4. Write a program

Replace `src/main.kode` with:

```kode
fn add(a: int, b: int) -> int {
    return a + b
}

print(add(2, 3))
```

```console
$ kode run src/main.kode
5
```

`kode run` compiles the file and runs the result; `kode check src/main.kode`
stops after the type check and is the fastest way to find a mistake. Add `-- a b`
after the file to pass arguments: `args()` is `["a", "b"]`.

## 5. Write tests

A `test "name" { ... }` block runs under `kode test` and is not part of the
program when you build it:

```kode
fn add(a: int, b: int) -> int {
    return a + b
}

print(add(2, 3))

test "add works" {
    assert(add(2, 3) == 5)
}

test "add handles negatives" {
    assert(add(-2, -3) == -5)
}
```

```console
$ kode test
PASS add works
PASS add handles negatives
2 passed, 0 failed
```

`kode test` with no argument runs every test block under the current folder. A
failing assertion prints the test name and the failed value, and the command
exits 1, so it can gate a CI job.

## 6. A small HTTP service

Add `src/server.kode`:

```kode
fn health(req: Request) -> Response {
    return Response.text("ok")
}

fn hello(req: Request) -> Response {
    return Response.text("hello from Kode")
}

routes = Router()
routes.get("/health", health)
routes.get("/hello", hello)

serve(8099, routes)
```

```console
$ kode run src/server.kode
kode: listening on http://localhost:8099
```

In another terminal:

```console
$ curl -s http://127.0.0.1:8099/health; echo
ok
$ curl -s http://127.0.0.1:8099/hello; echo
hello from Kode
$ curl -s -o /dev/null -w '%{http_code}\n' http://127.0.0.1:8099/nope
404
```

`serve` prints the address itself and blocks until the process is stopped. The
router answers 404 for an unknown path and 405 when a path exists with a
different method; `examples/web/api.kode` shows JSON responses, path parameters and
request bodies.

TLS is available through the same server; read the limits in
[STATUS.md](../STATUS.md) first — TLS servers are thread-per-connection today.

## 7. Build a release binary

```console
$ kode build src/main.kode -o shop --release
built shop
linked in 59 ms
$ ./shop
5
```

`--release` strips symbols. `src/main.kode` produces a 302 KB binary on macOS
arm64; `src/server.kode`, which pulls in the HTTP and runtime parts, produces a
354 KB one. Both are one file with no runtime beside them — the parts of the
runtime a program uses are embedded in it at link time. The current numbers, and
how to reproduce them, are in [benchmarks/report.md](../../benchmarks/report.md).

## 8. Deploy it

Copy the binary and run it. There is nothing to install on the target: no VM, no
interpreter, no shared runtime, no environment variable that points at a library.

```bash
scp shop server.example.com:/srv/shop/shop
ssh server.example.com /srv/shop/shop
```

For a service, a unit file is enough:

```ini
[Unit]
Description=shop
After=network.target

[Service]
ExecStart=/srv/shop/shop
WorkingDirectory=/srv/shop
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

The binary is for the platform it was built on. `kode target list` shows the
targets this installation can build for, and `kode build --target linux-x86_64`
cross-compiles when the matching runtime pack is installed (`kode target add`).
See [platforms.md](../reference/platforms.md) and [toolchain.md](toolchain.md).

## 9. Where to go next

| I want to… | Read |
| --- | --- |
| learn the syntax in one page | [cheatsheet.md](../reference/cheatsheet.md) |
| read the exact rules | [spec/](../reference/spec) |
| see a program that does more | [examples/](../../examples/README.md) |
| understand the compiler | [architecture.md](../architecture/compiler.md) |
| know what is implemented | [STATUS.md](../STATUS.md) |
| use my editor | [editors.md](editors.md) |
| add a dependency | [packages.md](packages.md) |

## Troubleshooting

- **`clang` is not found, or `ok compile` fails.** Install `clang` and a C linker,
  or point `KODE_CLANG` and `KODE_CC` at them; then rerun `kode doctor`.
- **`kode: command not found`.** The installer puts the binary in
  `~/.local/bin`; add it to `PATH`, or run `install.sh` again and read what it
  prints.
- **Windows shows a SmartScreen warning.** Expected: the installer and the
  compiler are unsigned. "More info" → "Run anyway", or build from source.
- **A dependency cannot be found.** Dependencies are folders added with
  `kode add <name> --path ../folder`, Git repositories pinned with
  `kode add <name> --git <url> --rev <commit>`, or registry packages added with
  `kode add <name> --registry <url> --version <version>`. See
  [packages.md](packages.md).

## What is not ready

Kode is at 0.3.x. Before you build something that matters on it, know that there
is no package registry, no debugger or stack traces, no C FFI, and that
reference cycles leak. The full list, with what is implemented and what is
planned, is [STATUS.md](../STATUS.md).
