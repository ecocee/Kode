<p align="center">
  <img src="docs/assets/banner.svg" alt="Kode — build small, ship native" width="100%">
</p>

<p align="center">
  <a href="https://github.com/ecocee/Kode/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/ecocee/Kode?style=flat-square&color=3b82f6"></a>
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square"></a>
  <img alt="LLVM backend" src="https://img.shields.io/badge/backend-LLVM-6366f1?style=flat-square">
  <img alt="macOS, Linux, and Windows" src="https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-0ea5e9?style=flat-square">
  <a href="docs/README.md"><img alt="Documentation" src="https://img.shields.io/badge/docs-map-111827?style=flat-square"></a>
</p>

<p align="center">A small, statically typed language that compiles to one native binary. No VM, no GC, tasks and channels.</p>

## Install

**macOS or Linux:**

```bash
curl -fsSL https://kode.ecocee.in/setup.sh | sh
```

**Windows (PowerShell):**

```powershell
irm https://kode.ecocee.in/setup.ps1 | iex
```

`setup` installs the `kode` compiler, installs `clang` and a C linker if missing (Xcode Command Line Tools on macOS, `clang`/`gcc` on Linux, LLVM/MinGW-w64 via winget on Windows), and runs `kode doctor`. If you already have a C toolchain, use [`install.sh`](https://kode.ecocee.in/install.sh) or [`install.ps1`](https://kode.ecocee.in/install.ps1). See [docs/guides/install.md](docs/guides/install.md) for checksums, offline installs, and [releases](https://github.com/ecocee/Kode/releases) (including `.deb` and `Kode-Setup.exe`).

**Uninstall:** `curl -fsSL https://kode.ecocee.in/install.sh | sh -s -- --uninstall` (or `sudo apt remove kode` for `.deb`; on Windows PowerShell `& ([scriptblock]::Create((irm https://kode.ecocee.in/install.ps1))) -Uninstall`).

**Use a coding agent:** Read https://kode.ecocee.in/setup.md and set up Kode.

## Examples

**Hello world** (`hello.kode`):

```kode
fn greet(name: string) {
    print("hello, ${name}!")
}

greet("world")
```

```console
$ kode run hello.kode
hello, world!
$ kode build hello.kode -o hello --release && ./hello
hello, world!
```

**Tasks and channels** (from [examples/concurrency/pipeline.kode](examples/concurrency/pipeline.kode)):

```kode
fn worker(jobs: Channel<int>, out: Channel<string>, count: int) {
    for i in 0..count {
        n = recv(jobs)
        send(out, "job ${n}: ${n * n}")
    }
}

jobs: Channel<int> = channel()
out: Channel<string> = channel()
w1 = spawn worker(jobs, out, 3)
w2 = spawn worker(jobs, out, 3)
for n in 1..=6 { send(jobs, n) }
close(jobs)
await w1
await w2
close(out)

results: [string] = []
while true {
    try { results.add(recv(out)) } catch e { break }
}
results.sort()
for line in results { print(line) }
```

**HTTP server** (from [examples/web/api.kode](examples/web/api.kode)):

```kode
fn health(req: Request) -> Response {
    return Response.text("ok")
}

fn get_user(req: Request) -> Response {
    return Response.text("user ${req.params["id"]}")
}

routes = Router()
routes.get("/health", health)
routes.get("/users/:id", get_user)
serve(8080, routes)
```

## Incremental builds

`kode check`, `build`, `run` and `test` keep content-addressed caches under the
user cache folder: unchanged checks and builds replay cached results, one-body
edits selectively recheck and reuse per-function LLVM objects, and passing test
graphs replay output while changed files rebuild. Caches validate source,
manifest, import-watch and option hashes, and fall back to the full pipeline on
interface changes, generics, debug/wasm builds or cache errors. Use `--no-cache`
or `KODE_INCREMENTAL_CACHE=off` to disable them (ADR 0073; measured results in
[benchmarks/report.md](benchmarks/report.md#incremental-compilation)).

## HTTP benchmark

Reproducible single-worker comparison (`wrk -t2 -c100 -d5s`, `KODE_HTTP_WORKERS=1`, `GOMAXPROCS=1`, `THREADS=1`) via [benchmarks/http/compare.sh](benchmarks/http/compare.sh) on Darwin arm64 ([full results](benchmarks/http/compare.md)):

| Server | `/hello` req/s | `/json` req/s | `/hello` p50 | `/json` p50 |
| --- | ---: | ---: | ---: | ---: |
| **Kode (`0.3.16`)** | 201,509 | 203,893 | 280 µs | 284 µs |
| Go (`1.27`) | 178,881 | 177,703 | 548 µs | 552 µs |
| Node.js (`v24`) | 157,562 | 158,150 | 608 µs | 618 µs |
| Python (`3.14`) | 41,772 | 40,782 | 2.35 ms | 2.39 ms |

In a 1 vCPU / 1 GiB Docker container ([benchmarks/http/stage2.sh](benchmarks/http/stage2.sh), [report](benchmarks/http/report.md)), `kode build server.kode --release` measured **60,374 req/s** (`oha`) / **91,417 req/s** (`wrk`) on `/hello` at `c=100`.

## How Kode compares

| Language | Output | Memory | Concurrency | Ecosystem |
| --- | --- | --- | --- | --- |
| **Kode** | Single native binary (LLVM) | Reference counting (`weak` for cycles) | `spawn`/`await` tasks & `Channel<T>` | Early `0.3.x` (path, Git, registry deps) |
| **Go** | Single native binary | Tracing GC | Goroutines & channels | Mature |
| **Rust** | Single native binary (LLVM) | Compile-time ownership / borrow checker | OS threads & `async`/`await` | Mature (`crates.io`) |
| **Python** | Bytecode / interpreter | Reference counting + cycle GC | `asyncio`, threads (GIL) | Mature (PyPI) |

## Known limitations

- **Reference counting uses `weak` references for cycles** (`KODE_LEAK_CHECK=1` reports strong-cycle hints at single-threaded exit; `KODE_CYCLE_COLLECT=1` enables the opt-in exit-time collector).
- **Channels carry plain values only** (`int`, `float`, `bool`, `string`, or `Channel<T>`, `E0243`).
- **TLS servers are thread-per-connection** (~1,024 connection ceiling); plaintext HTTP uses the event loop.
- **C FFI** (`extern fn`) supports scalars, `ptr`, temporary C strings and named callbacks; structs, string returns and ownership transfer are not mapped yet; self-hosted compiler is front-end only (no codegen).
- **Windows uses MinGW-w64** (unsigned binaries; MSVC is not supported).

See [docs/STATUS.md](docs/STATUS.md) for the full feature matrix and [CHANGELOG.md](CHANGELOG.md) for release notes.

## Learn more & community

- **Docs:** [Documentation map](docs/README.md) · [Cheat sheet](docs/reference/cheatsheet.md) · [Spec](docs/reference/spec) · [Architecture](docs/architecture/compiler.md)
- **Community:** [GitHub Discussions](https://github.com/ecocee/Kode/discussions) · [Issues](https://github.com/ecocee/Kode/issues) · [Contributing](CONTRIBUTING.md) (`git commit -s` DCO required)
- **Build from source:** `git clone https://github.com/ecocee/Kode.git && cd Kode && cargo build --release -p kode-cli` (Rust 1.91+, `clang` 15+, C linker)

## History & Use of AI

Kode started in May 2025 as a small language project by Sreeraj V Rajesh
(`cyberkutti-iedc`). It changed compiler implementations several times. Today it
is a Rust compiler that emits textual LLVM IR, with a self-hosted front end
written in Kode. The maintainer is Ecocee, with contributions from Akhil
Joseph, arun, chaithuraj and others; see the git history for the full record.

AI coding assistants helped with parts of the compiler, tests, benchmarks,
documentation and maintenance. Recent commits and pull requests record Claude
co-authors and Freebuff assistance where those tools were used. AI-assisted
changes follow the same rules as human changes: tests, documentation, review
and DCO sign-off. Language design, the memory model and project direction stay
with the maintainer.

Kode is an experiment in AI-assisted language work, but it is not an AI-only
project. People write, review, test and sign every change. AI tools help with
speed and repetitive work; they do not replace the specification, tests or
review process.

## License

[Apache-2.0](LICENSE) · ship [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) when redistributing compiled binaries · see [TRADEMARKS.md](TRADEMARKS.md).

<p align="center"><sub>Kode 0.3.19 · runtime ABI 0006 · made by <a href="https://github.com/ecocee">Ecocee</a></sub></p>
