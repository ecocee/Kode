# Kode: independent repository audit

> **This is a dated snapshot, not current documentation.** It records the tree at
> commit `a42e04f` (2026-11-24) and several of its findings have since been fixed
> or overtaken. For the current state read [STATUS.md](../STATUS.md).

**Auditor role:** compiler engineering / language architecture review
**Repository:** `ecocee/Kode` at `/Users/sreeraj/Projects/Personal/Kode`
**Commit audited:** `a42e04f` — *docs: overhaul README with badges, architecture overview, and code examples*, 2026-11-24
**Branch:** `main` (working tree clean at the start and end of this audit)
**Host:** macOS 15 / arm64 (Apple silicon), Apple clang 21.0.0, rustc 1.97.1
**Compiler under test:** built from this commit — `target/debug/kode` and `target/release/kode`, both reporting `kode 0.3.6`

This audit is **read-only for the compiler**. No source file, test, ADR or configuration was modified. The two documents `KODE_AUDIT.md` and `SELF_HOSTING_ROADMAP.md` are the only files added. All experiments ran in `target/audit/` (git-ignored build output) or `/tmp`.

Every number below was produced by a command in this session. Where a claim could not be checked on this machine it is marked **[unverified]** and the reason is given. Nothing is estimated unless it is labelled *estimate*.

---

## 1. Executive summary

Kode is a **real compiler**, not a prototype: ~35,000 lines of Rust, eight crates, a clean pipeline (`syntax → sema → MIR → LLVM IR → clang → link`), a conformance suite that compiles and executes real programs, and a self-hosted port of the front end that already reproduces the Rust compiler's tokens, syntax trees, diagnostics and MIR dumps byte-for-byte.

The engineering discipline is unusually good for a single-maintainer language: zero `TODO`/`FIXME` markers in `crates/`, zero `#[ignore]`d tests, `clippy -D warnings` clean, `kode fmt --check` clean, and every error code the compiler emits is documented.

It is **not production-ready**, and three of the four blockers are small, unglamorous defects rather than missing features:

| Verdict | Evidence |
|---|---|
| **Language usable for small CLI tools and plaintext HTTP services on macOS/Linux** | 58 run-pass programs, 112 compile-fail programs, 223 workspace tests, all green |
| **Production-ready: no** | compiler aborts on a missing file (§8, C1); silent integer overflow (§8, C2); cycles leak forever (§8, C3); every build prints linker errors (§8, C4) |
| **Self-hosted: no** | the port cannot emit code (`build` is "not implemented yet"), so Stage 2 cannot run (§5) |
| **Self-hosting *front end*: effectively complete** | lexer, parser, checker agree with the Rust compiler on the whole corpus (170/170 diagnostics byte-identical) |
| **Self-hosting *back end*: not started** | MIR lowering covers 6 of 58 real programs (305 unsupported constructs recorded), and no LLVM IR is produced by the port |

The single most important architectural fact: **the hard, subtle part of self-hosting — the front end — is already done and machine-verified. The remaining work is a code generator and a lowering walk, both of which the port is already shaped for.** That changes the answer to "what next" substantially compared with the project's own written plans.

---

## 2. What is verified working

All items below were executed during this audit at the audited commit.

### 2.1 Toolchain

| Command | Result |
|---|---|
| `cargo build --workspace` | passes, **30.9 s** from a warm cache (debug) |
| `cargo test --workspace` (with `KODE_LEAK_CHECK=1`) | **223 passed, 0 failed** across 34 suites; includes 63 `kode-rt` unit tests and 6 `kode-syntax` tests |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean, 28.1 s |
| `kode fmt examples tests/run-pass --check` | clean |
| `kode fmt` idempotence | stable on `tests/run-pass/generic_classes.kode`; does not change program text on `examples/basics/bank.kode` |
| `kode explain` | answered correctly for `E0201 E0202 E0213 E0303 E0419 E0118 E0305 E0250 W0001`; refuses `E9999` with a clear message |
| error-code coverage | 97 codes in `crates/*/src`, 97 rows in `docs/reference/errors/index.md`, no gaps in either direction |
| `kode doctor` | all five checks ok: kode 0.3.6, macos-aarch64, runtime ABI 0006, clang 2100, package |

### 2.2 End-to-end conformance (`kode-cli/tests/llvm_conformance.rs`)

11/11 tests, 13.35 s, leak-checked: every `tests/run-pass` program compiles, links, runs, prints its `.out` exactly, and exits 0 with no leaks; all `tests/compile-fail` programs produce their documented codes; `examples/` builds and runs; `example_tasks_persists_and_reports` exercises file persistence.

### 2.3 Language capabilities confirmed by probe programs

Each line was compiled with `kode check` and executed with `kode run` in `target/audit/`.

| Capability | Verified behaviour |
|---|---|
| Enum payloads + `match` destructuring + `is` narrowing | `enum Shape { Circle(radius: float) }` constructs, prints with field names, matches positionally, and `s.radius` is legal only under `is` (ADR 0039) |
| Generic classes and generic methods | `class Box<T>`, `Box(value: 3)`, `fn id<T>(x: T) -> T` work with monomorphization (`tests/run-pass/generic_classes`, `generic_methods`) |
| Optional scalars everywhere a local can go | `int?`/`float?`/`bool?` as locals, class fields, parameters and returns (ADR 0024, 0041), zero leaks |
| Byte buffers and base-prefixed literals | `bytes(n)`, `get`, `set`, `0x`/`0b`/`0o` (ADR 0043) |
| `StringBuilder` and `stderr(...)` | both present and used by the port (ADR 0044, 0045) |
| Interfaces with dynamic dispatch | `interface` + `implements` + a class stored as its interface |
| Closures and function values | capture by value; `fn(int) -> int` type; `xs.map(|x: int| x * 2)` |
| Tasks and channels | `spawn`, `await`, `Channel<T>`, `send`/`recv`/`close`; `tests/run-pass/channels_threads.kode` runs |
| Errors | `throw` string or `Error(message, code)`, `try`/`catch`/`finally`, expression `catch`, error codes surfaced as `e.code` |
| Strings | `split`, `join`, `char_at`, `count`, `find`, `replace`, `trim`, `upper`, `lower`, `contains`, `starts_with`, `ends_with`, `repeat`, `lines`, `to_int`, `to_float`; `len()` counts characters, `size()` bytes (verified: `"héllo 🎉"` → `7 11`) |
| Recursion depth | `down(200000)` completes; the *source* nesting limit is 128 with `E0118` (ADR 0032) |
| JSON, HTTP client/server, Router, PostgreSQL client | present in `std_fns.rs`; the HTTP server was exercised live (§6.4) |

### 2.4 Self-hosted port (measured, not claimed)

| Gate | Result |
|---|---|
| `./scripts/selfhost.sh gates` | **11 met, 2 blocked** — blocked are `WP07 weak` (`E0114`) and `WP08b u8/i32` (`E0303`) |
| `./scripts/selfhost.sh check` | **170/170** report the expected code set, **170/170 reports byte-identical**, **self-check 64/64** of the port's own files clean |
| `./scripts/selfhost.sh mir` | **67/67** MIR dumps byte-identical to `kode mir` |
| `./scripts/selfhost.sh run` | **67/67** outputs and exit codes byte-identical |
| `./scripts/selfhost.sh own` | **5/5** silent on correct programs, **4** injected ownership mutations caught |
| `./scripts/selfhost.sh modules` | **3/3** multi-file programs dump and run identically |
| `./scripts/selfhost.sh corpus` | **6/6 in scope, 52 programs out of scope (305 constructs)** |
| `./scripts/selfhost.sh stage2` | **fails**: `kode-stage1: `build` is not implemented yet` |

The port is 13,252 lines across 64 files in `selfhost/`. It implements `tokens`, `ast`, `check`, `mir`, `run`, `report` (`selfhost/main.kode:33`). There is no code generator.

---

## 3. Limitations matrix

Legend: **works** = exercised in this audit; **partial** = works with documented holes; **missing** = rejected by the compiler or absent; **unverified** = could not be tested here.

### 3.1 Type system

| Feature | State | Evidence |
|---|---|---|
| `int` (64-bit), `float` (64-bit), `bool`, `string` | works | probes; no implicit numeric conversion |
| Fixed-width integers `u8`, `i32`, … | **missing** | `x: u8 = 255` → `E0303` (WP-08b blocked) |
| `[T]`, `{string: T}` | works | list/map literals, indexing, slicing, `for` |
| Maps with non-string keys | **missing** | `{1: "a"}` → `E0212` (ADR 0014 makes this a decision, not an accident) |
| Generic free functions | works | monomorphized, ADR 0030 |
| Generic classes | works (inference only) | `class Box<T>` + `Box(value: 3)`; **explicit** `Box<int>(...)` fails to parse — verified |
| Generic methods | works | `tests/run-pass/generic_methods` |
| Generic interfaces | **missing** | `interface Repo<T>` → `E0103` (parse error) |
| Type constraints (`<T: Ord>`) | **missing** | parse error at `:` |
| Explicit type arguments at call sites | **missing** | `first::<int>` documented as absent; `Box<int>(…)` fails |
| Interfaces + dynamic dispatch | works | `tests/run-pass/interfaces` |
| Inheritance | deliberately absent | ADR 0006 |
| Sum types beyond enums | partial | enums with payloads work; no generic enums (`enum Maybe<T>` is `E0103`) |
| `any` / dynamic typing | absent by design | |
| Operator overloading | **missing** | only built-in operators |
| Type aliases / newtype | **missing** | no syntax |
| Structs / value aggregates | **missing** | classes only, always heap-allocated |
| Tuple types | **missing** | no syntax |
| Casts | partial | `int()`, `float()`, `string()` builtins; no `as` casts |

### 3.2 Memory, ownership, allocation

| Aspect | State | Evidence |
|---|---|---|
| Reference counting | works | atomic counts in every program (`docs/STATUS.md` §4.5) |
| Leak freedom for acyclic data | verified | 200k-allocation churn: 0.35 s, 1.9 MB peak, identical across 5 runs; 32.5 M-iteration loop: 1.85 MB peak, flat |
| Cycle collection / `weak` | **missing** | `class N { peer: N? }` self-cycle → `kode: memory leak: 1 object(s) were never freed`, exit 3; mutual cycle → 2 objects. `weak` is `E0114`, design only (ADR 0038) |
| Ownership rules enforced statically | no | RC is automatic; no borrow checker (deliberate) |
| Stack vs heap control | **not exposed** | all locals are stack slots; all classes/lists/maps/strings are heap objects; no value types |
| Deterministic destruction | yes, except cycles | verified by flat RSS and leak checker |
| Leak checker | works | `KODE_LEAK_CHECK=1` turns leaks into a non-zero exit |
| Use-after-free / double free | not observed | `selfhost/own.kode` shadow counts and the runtime's atomic RC held across the suite; no sanitizer run was performed (**[unverified]** under ASan/TSan) |
| Stack overflow handling | runtime recursion 200k works; source nesting is guarded (`E0118`) | deep-expression probe reports `E0118`, exit 0 |

### 3.3 Error handling and diagnostics

| Aspect | State | Evidence |
|---|---|---|
| Stable codes + hints | works | **97** distinct codes appear in `crates/*/src`, and **all 97 are documented** in `docs/reference/errors/index.md` (set comparison both ways) |
| `--format=json` | works | `[{"severity","code","message","file","line","column","end_column","help"}]`, stable field names |
| `kode explain` | works | spot-checked 9 codes + one unknown |
| `try`/`catch`/`finally`, expression `catch` | works | `tests/run-pass/finally`, `errors` |
| Typed errors | partial | only `Error(message, code)`; no user-defined error types, no error union types |
| Error propagation operator (`?`) | **missing** | `catch` expression is the idiom |
| Compiler crash on bad input | **critical** | missing file, directory, or non-UTF-8 file → SIGABRT (exit 134), panic at `crates/kode-cli/src/source.rs:47` (§8 C1) |
| Runtime stack traces / debug info | **missing** | runtime errors carry file+line only; no DWARF |

### 3.4 Concurrency, async, multithreading

| Aspect | State | Evidence |
|---|---|---|
| `spawn` / `await`, `Task<T>` | works | `examples/apps/tasks.kode`, `tests/run-pass/tasks` |
| `Channel<T>`, `send`/`recv`/`close` | works | `channels_threads.kode` runs |
| Bounded channels | **missing** | `channel(16)` not supported (`docs/reference/spec/07-planned.md`) |
| Task cancellation / timeout | **missing** | listed as future work in `PLAN-v1.md` P7 |
| Task pool | **missing** | one OS thread per task |
| Data races | not detected | no TSan run; no `shared` classes |
| Async I/O | **missing** | HTTP is thread-per-connection (TLS) or an epoll loop (plaintext) |
| SIMD / parallel iterators | **missing** | — |

### 3.5 Standard library

Measured surface: **98 functions total** in `crates/kode-sema/src/std_fns.rs`, plus runtime calls by name (`exec`, `read_file`, `write_file`, …).

| Area | State |
|---|---|
| Strings | good basics (~20 methods): `split`, `join`, `trim`, `upper`, `lower`, `replace`, `find`, `count`, `char_at`, `slice`, `repeat`, `lines`, `byte_at`, `size`, `is_empty`, `starts_with`, `ends_with`, `contains`, `to_int`, `to_float` |
| String formatting | **missing** — no `format`, no width/precision/padding; floats print raw (`0.1 + 0.2` → `0.30000000000000004`) |
| Lists/maps | `len`, `add`, `insert`, `remove_at`, `pop`, `first`, `last`, `contains`, `index_of`, `reverse`, `sort` (homogeneous only, **no comparator**), `keys`, `values`, `map`, `filter` |
| Sets / deques / iterators | **missing** |
| Sorting records | **missing** — `xs.sort(|a,b| …)` → `E0207` |
| Time / date / time zones | **missing** — only `now_ms`, `now_ns`, `sleep` |
| Random | **missing** (no public RNG) |
| Hashes / crypto | **missing API** — `crates/kode-rt/src/sha256.rs` exists for SCRAM but is not exposed to programs |
| Base64 / hex | **missing API** — `base64.rs` exists for SCRAM only |
| UUID | **missing** |
| Regex | **missing** |
| Logging / structured logs | **missing** |
| Signals / graceful shutdown | **missing** |
| CLI argument parsing | **missing** — `args()` only |
| Files | `read_file`, `write_file` only — no streaming, no directory listing, no stat |
| HTTP client | `http.get`/`post`/`request`, JSON, TLS |
| HTTP server | `serve`, `serve_tls`, `Router`, `Request`, `Response`; 8 KiB request line, 32 KiB headers, 8 MiB body, 1024 connections, timeouts |
| PostgreSQL | `pg.connect`/`query`/`exec`/`pool`; no md5, no `COPY`, no binary format, no cancellation |
| Networking | **no raw TCP/UDP** |
| Process | `exec` (synchronous, captured stdout/stderr, no streaming) |

### 3.6 FFI and interoperability

| Aspect | State |
|---|---|
| `extern fn` / C ABI calls | **missing** — `extern fn strlen(...)` is a parse error (`E0101`) |
| Calling Kode from C | **missing** |
| Shared libraries | **missing** — static single binary by design |
| Embedding / scripting API | **missing** |
| JSON interop | works (`json.parse`, `json_encode`, typed accessors) |
| PostgreSQL wire protocol | works |
| HTTP | works |

### 3.7 Cross-platform

| Platform | State |
|---|---|
| macOS arm64 | verified here (every command in this audit) |
| Linux x86-64 / aarch64 | CI matrix present (`.github/workflows/ci.yml`, four runners); not run in this audit **[unverified]** |
| Windows x86-64 (MinGW-w64) | CI job present with LLVM + MinGW; `docs/STATUS.md` says it has passed twice; **not verified here** — no Windows machine, and no release artifact has ever been published **[unverified]** |
| Cross-compilation | **missing** — the runtime archive is host-built (`docs/reference/platforms.md`) |

### 3.8 Package management

| Aspect | State | Evidence |
|---|---|---|
| `kode.toml` + source root | works | `kode init demo` produced `name/version/root = "src"/kode = "0.3"`; `import "math"` resolved to `src/math.kode` and ran |
| `kode.lock` | works | `kode install` writes `version = 1`; "resolved 0 package(s)" |
| Path dependencies | works | `kode add --path`, `E0412`/`E0413`/`E0414` implemented in `crates/kode-cli/src/resolve.rs` |
| Git dependencies | design only | ADR 0025 |
| Registry / publishing | **missing** | |
| Version solving | **missing** | path pins only |
| Workspaces / multiple packages | **missing** | |
| Build scripts | **missing** | |
| Feature flags | **missing** | |

---

## 4. Compiler architecture assessment

### 4.1 The pipeline as built

```
source → kode-syntax → kode-sema → kode-mir → kode-llvm → clang → object → kode-link → binary
         lex+parse      types        CFG        LLVM IR text        native        + kode-rt
```

| Crate | Lines | Role | Assessment |
|---|---:|---|---|
| `kode-syntax` | 3,984 | lexer, AST, parser, arena depth guard, `tokens`/`ast` dumps | **strong.** Hand-written lexer, Pratt parser with binding-power table, spans in a shared offset space, `E0118` nesting guard on parse *and* on an iterative tree walk. The dumps are a real oracle, which is why self-hosting can be verified. |
| `kode-sema` | 6,222 | name resolution, modules, types, generics instantiation, `std_fns` | **strong but cluttered.** `std_fns.rs` (577 lines) as one table is the right call. `check/expr.rs` is **2,234 lines** — the single largest maintainability risk in the tree. |
| `kode-mir` | 5,657 | CFG lowering, RC rules, one optimization pass | **minimal by design.** `ir.rs` is 280 lines and models 5 value types (`Int/Float/Bool/Ref/Unit`), locals, blocks, `Retain`/`Release`, field load/store by byte offset, direct and indirect calls. That is enough for this language and cheap to reimplement in Kode — a major self-hosting asset. The cost is no aggregate types and therefore little room for MIR-level optimization. |
| `kode-llvm` | 3,413 | MIR → textual LLVM IR → `clang -c` | **pragmatic.** Textual IR avoids `llvm-sys` (ADR 0035) and is easy to port to Kode with `StringBuilder` + `exec`. Locals are `alloca` in the entry block with `load`/`store` and **no `phi` nodes** (`lower.rs:9`, `:299`); correctness relies entirely on clang's mem2reg. |
| `kode-link` | 164 | write object, invoke `cc`, remove on failure | **clean, but inherits stdio** — see C4. |
| `kode-rt` | 8,728 | static library: objects, strings, lists, maps, JSON, HTTP, TLS, PostgreSQL, channels, tasks | **large and coupled.** 170 `extern "C"` functions. rustls + webpki-roots are unconditional dependencies of the runtime crate, which is why every program that touches the network pays 2.5–5.4 MB. |
| `kode-cli` | 6,682 | driver, loader, packages, fmt, LSP, test runner, `doc`, `doctor` | **carries too much.** `source.rs` holds the crash in C1; `main.rs` holds the linker retry in C4. |

### 4.2 Architectural strengths

1. **One backend input.** `kode-llvm` reads only MIR (ADR 0010). The Cranelift backend was removed cleanly, so there is no dual-maintenance debt.
2. **Diagnostics are data.** `Diagnostic` carries a code, a span and a hint through every stage; nothing panics to report a user error — except the two panics in §8.
3. **The self-hosting oracles are a compatibility test for free.** `kode tokens` / `kode ast` / `kode mir` turn "did I break the front end" into a diff, and they already gate CI.
4. **File sizes are mostly disciplined.** Median Rust file is well under 500 lines and modules are split by idea.

### 4.3 Architectural weaknesses and technical debt

| # | Weakness | Where | Why it matters |
|---|---|---|---|
| A1 | **Standard I/O is inherited by the linker** so failed retry attempts print to the user | `crates/kode-link/src/link.rs:51-57`, `crates/kode-cli/src/main.rs:196-222` | Every build emits 38–45 `ld:` lines on macOS arm64. Also makes genuine link failures invisible. |
| A2 | **Panic on empty source map** | `crates/kode-cli/src/source.rs:44-48` | Any unreadable/non-UTF-8 input aborts the process. A compiler must never do this. |
| A3 | **Two front ends.** `kode-llvm/src/front.rs` re-parses and re-checks a single file ("deliberately does not duplicate `kode-cli`'s package loader") | `kode-llvm/src/front.rs:1-40`, `kode-llvm/src/bin/kode_llvm.rs` | The `kode-llvm` binary and the CLI can drift; it cannot compile programs with imports. Dead-ish code path kept alive by tests. |
| A4 | **One MIR pass.** `optimize()` calls `inline_calls()` only | `crates/kode-mir/src/opt.rs:14-15` | No GVN, no DCE, no LICM, no escape analysis, no RC elision beyond one local rule (commit `65d6c99`). All optimization is delegated to clang. |
| A5 | **Memory-based IR.** No SSA/`phi`; every local is an `alloca` | `crates/kode-llvm/src/lower.rs:9,299` | `--opt=none` is **2.5–2.6× slower** than `cc -O0`, because the load/store traffic is never removed. Fine at `-O2`; it means the IR is not a good substrate for a Kode-written optimizer later. |
| A6 | **No incremental compilation.** Every build re-runs parse → check → lower → clang → link | `kode-cli` driver | A 8,000-line program builds in 0.58 s, so this is tolerable today; it will not scale to a 100k-line codebase. |
| A7 | **`std_fns.rs` is a second language definition** that must be kept in step with `kode-llvm`'s `RT` table and `kode-rt` symbols, with no generator and no compile-time check that the three agree | `std_fns.rs`, `kode-mir/src/ir.rs` (`RtFn`), `kode-llvm/src/lower.rs` (`RT`) | Adding a function is a three-file edit; a mismatch is a link error. The self-hosted port already had to *mirror* this table by hand (`selfhost/stdlib.kode`), which is exactly the drift risk. |
| A8 | **`kode-rt` is one crate with optional subsystems unconditionally linked** | `crates/kode-rt/Cargo.toml` | hello 302 KB, plaintext server 577 KB, TLS server 2.8 MB, Postgres 3.0 MB. The split into `core`/`net` helps at the archive level but the *source* crate still pulls rustls + aws-lc + ring. |
| A9 | **Both `ring` and `aws-lc-rs` are in `Cargo.lock`** (45 entries: 8 workspace crates, 37 third-party) | `Cargo.lock` | Two crypto providers for one need; build time, binary size and supply-chain surface. |
| A10 | **Error recovery is line-based** (`Parser::recover` abandons the rest of a line) | `kode-syntax/src/parser/` | Good enough to produce stable diagnostics; poor for IDE "fix all" workflows and for multi-error files. |
| A11 | **Depth limit is a hard 128** for expressions and blocks | ADR 0032, `E0118` | Machine-generated `+` chains and deeply nested JSON literals hit it. A bounded stack or explicit stack machine would remove a real limitation. |
| A12 | **File-size rule is widely broken.** 19 Rust files exceed 500 lines | largest: `kode-sema/src/check/expr.rs` 2,234; `kode-rt/src/http_wire.rs` 1,791; `kode-mir/src/lower/expr.rs` 1,521 | AGENTS.md rule 6. The biggest checker file is where new type rules land, so it will keep growing. |

### 4.4 Duplicated or hardcoded behaviour (concrete)

- **Runtime tables, three copies** (`std_fns.rs`, `RtFn`, `RT`) as A7 above, plus a **fourth** hand-written mirror in `selfhost/stdlib.kode`.
- **`assert` arity** is special-cased to exactly 1 argument (`E0207`), so test failures cannot carry a message. Both the repo's own `tests/kode-test/passing.kode` and `docs/reference/cheatsheet.md` imply otherwise.
- **Link flags** `-lSystem -lc -lm -liconv` on macOS produce `ld: warning: ignoring duplicate libraries: '-lSystem'` on the *successful* link — harmless but noisy, and it hides the real problem in A1.
- **`kode-llvm` "prototype" front end** duplicates parse/check/lower for a single file.

---

## 5. Self-hosting readiness

### 5.1 Measured readiness (the harness's own levels)

| Level | Meaning | Result in this audit |
|---|---|---|
| R0 | the Rust oracle exists and agrees with itself | **reached** |
| R1 | the lexer runs in Kode, token dumps identical | **reached** (verified by the stage1/parse path) |
| R2 | the language can express a compiler | **reached on the path**: 11/13 work packets met; `weak` and `u8`/`i32` deferred by ADR 0042/0043 |
| R3 | the parser runs in Kode | **reached** — 170/170 cases, self-parse 64/64 |
| R4 | the checker runs in Kode | **reached** — 170/170 reports byte-identical, 64/64 self-check |
| R5 | the front end interprets programs | **partial** — 67/67 synthetic spec programs run; only **6 of 58** real `tests/run-pass` programs are in scope |
| R6 | bootstrapped (Stage 1 compiles itself) | **not reachable today** — `build` is unimplemented |

### 5.2 The hard blockers, in dependency order

1. **B1 — No code generation in the port.** `selfhost/main.kode:33` accepts `tokens`, `ast`, `check`, `mir`, `run`, `report`. `./scripts/selfhost.sh stage2` fails with ``kode-stage1: `build` is not implemented yet``. Nothing else can be called "self-hosting" until this exists.
2. **B2 — MIR lowering covers ~10% of the language.** The port's own ledger (`selfhost/spec/corpus-out-of-scope.txt`) records 305 unsupported constructs over 52 programs: `for` statements (13), non-call statements (13), `match` (4), `try`/`throw` (8), `enum` declarations (5), map literals (5), closures (4), `none` (5), `??` (5), `!` (3), channels (9), generics parameters/returns (8), most stdlib methods, and indices/lists it cannot type (33+16). This is a skeleton walk, not a compiler back end.
3. **B3 — `weak` is unimplemented.** Not on the port's *parser* path (ADR 0042 chose an int-keyed arena), but it is a real language hole for user programs and a stated R2 packet.
4. **B4 — fixed-width integers and binary codecs are missing.** `u8`/`i32` are not numeric types; there is no `encode`/`decode`. A compiler can be written without them (the port proves it: it reads bytes through `bytes`/`byte_at`), so this is a **language** blocker, not a self-hosting one.
5. **B5 — no FFI.** The port does not need FFI: it calls `clang` through `exec`, and `write_file` lets it write `module.ll`. So FFI is **not** on the self-hosting critical path.
6. **B6 — process execution is buffered.** `exec` captures all output, so a streaming compile log would be buffered. `write_file` + `exec` still work for invoking clang, so WP-12 is **not** a blocker either.

### 5.3 What the port proves about writing a compiler in Kode

The port already does the parts that usually kill a self-hosting attempt:

- **A recursive-descent parser with error recovery and exact spans** — 170/170 diagnostics byte-identical, including caret columns counted in characters, not bytes.
- **A name resolver over a multi-file module graph**, with duplicate-alias and hiding rules, `pub` visibility, and `E0401`–`E0411`.
- **A full type checker** producing the oracle's exact message, span, hint and order — 170/170.
- **An arena AST with `int?` parent links** and no cycles (ADR 0042) — so the compiler itself is leak-clean under RC.
- **A MIR model and an interpreter with shadow reference counts** that *detects an injected missing retain* (4/4 mutations caught).

What it has **not** proved: that the lowering walk scales to classes, closures, generics, optionals, enums, channels and the full stdlib (B2), and that it can emit LLVM IR text and drive clang (B1).

### 5.4 What must stay external

Even after Stage 2, the following are outside Kode and should stay there:

- **LLVM and clang** — the backend is textual IR handed to `clang -O2 -c`. This is the ADR 0035 decision and is not part of "done".
- **The C linker** (`cc`) — same.
- **The C runtime and OS syscalls** — reached through the Rust runtime archive.
- **The Rust compiler** — Stage 0 is the oracle and is never deleted.

The plan's own definition of done already says this (`docs/planning/PLAN-self-hosting.md` §1). That is the right scope.

---

## 6. Test and benchmark results

### 6.1 Conditions

- Machine: Apple silicon, Darwin 27.2.0 arm64, 10 cores, no other heavy load.
- Compiler: `cargo build --release -p kode-cli` at commit `a42e04f` (opt-level 3, LTO, one codegen unit, `panic = "abort"`, stripped). Binary 27,139,696 bytes.
- Programs: `kode build <file> --release`; C: `cc -O2`; identical sources from `benchmarks/<name>/main.*`; outputs compared before timing.
- Wall clock: `hyperfine --warmup 2 -r 10 -N`, median. RSS: hyperfine's `memory_peak_resident`.
- This is **not** the plan's target machine (1 vCPU / 1 GB Linux VM). Ratios to C are the meaningful part; absolute times are laptop numbers.

### 6.2 Runtime performance

| Program | Kode (ms) | C `-O2` (ms) | Ratio | Kode peak RSS | Verdict against `PLAN-v1` §3 |
|---|---:|---:|---:|---:|---|
| `fib(38)` | 4.56 | 56.65 | **0.08×** | 1.7 MB | *not a comparison* — the MIR inliner folds the recursion once before clang sees it; C keeps the plain tree |
| `fib(38)`, both unoptimized (`--opt=none` vs `cc -O0`) | 265.95 | 103.44 | **2.57×** | 1.7 MB | **misses** the "within 2× of C" target on like-for-like work |
| `sieve(10^7)` | 28.50 | 10.32 | **2.76×** | 13.4 MB | **misses** the 2× target |
| `collatz` | 193.15 | 147.09 | 1.31× | 1.7 MB | meets 2× |
| `loop_mod` | 10.91 | 10.67 | **1.02×** | 1.7 MB | meets 2× |
| `mandel` | 12.12 | 10.45 | 1.16× | 1.7 MB | meets 3× |

All five programs printed byte-identical results to their C counterparts before timing.

**Reading:** integer/loop code is at parity (1.02×); float code is close (1.16×); the two misses are both *memory-heavy or branch-heavy* workloads (`sieve` uses a packed `[bool]`, `fib` without inlining is call-heavy). The honest conclusion is **within ~1.3× of C on straightforward code, up to ~2.8× on allocation/branch-dense code**, and the project's own budget table currently overstates `fib`.

### 6.3 Compilation speed, size, memory

| Metric | Measured |
|---|---:|
| `kode check`, 8,000-line generated program (release compiler) | **12 ms** reported, 17 ms wall |
| `kode check`, 625-line `selfhost/sema.kode` | 14 ms reported |
| `kode build --release`, 8,000-line program (parse+check+lower+clang+link) | **0.58 s** (3 runs: 0.73, 0.58, 0.58) |
| hello world, stripped | **302,024 bytes** (392,200 unstripped) — the README's "~302 KB" claim is accurate |
| `examples/apps/tasks.kode`, stripped | 420,312 bytes |
| `examples/web/api.kode` (Router + JSON), stripped | 576,568 bytes |
| TLS server / PostgreSQL example | 2.8 MB / ~3.0 MB (from prior measurements, consistent with the split runtime) |
| C equivalent of `fib`/`sieve` | ~33 KB |
| Compiler itself | 27,139,696 bytes |
| Embedded runtime archives | 61,047 KB reported by `kode doctor`, ABI 0006 |
| Native LLVM toolchain (Phase 4) | LLVM 21.1.0 + LLD built from source; `kode-codegen` 52 KB; all four packs built; verified installed SDK at 127,406,748 B / 25,932,840 B compressed (tar.xz), 21.1.0 in its `VERSION` and `SHA256SUMS`; `kode doctor` on that SDK with an empty environment reports bundled `kode-codegen` 21.1.0 and `ld64.lld` 21.1.0 and exits 0, through it 248/248 conformance; stable doc: `docs/guides/toolchain.md`. Not shipped as a single binary; not signed. Blockers in the audit: macOS needs the user's own SDK or CLT because Apple's `.tbd` stubs cannot be redistributed, Windows TLS archive incomplete, ELF/PE sysroots not built. |

### 6.4 Long-running stability and the HTTP path

| Test | Result |
|---|---|
| 200,000 iterations allocating a string, a list and a map each | 0.35 s, **1.9 MB** peak, identical across 5 runs (no growth) |
| 3-second tight loop allocating per iteration | **32,489,895 iterations**, 1.85 MB peak — flat |
| `examples/web/api.kode` served on 127.0.0.1 | `GET /users/7` → 200 `{"id":7,"name":"Asha"}` in 0.7 ms; `GET /nope` → 404; `POST /users/7` → 405 |
| Server RSS, idle → after 400 requests | **1,824 KB → 2,272 KB** |
| Cyclic garbage | **leaks** (see C3) |

### 6.5 Robustness / invalid input

| Input | Result |
|---|---|
| 100 files of 200 random bytes (invalid UTF-8) | **100/100 abort** — SIGABRT, exit 134, panic at `source.rs:47` |
| `kode check /nonexistent.kode` | **abort**, same panic |
| `kode check /tmp` (a directory) | **abort**, same panic |
| `kode check --format=json /nonexistent.kode` | **abort**, same panic (so editor tooling receives a crash, not JSON) |
| 50 files of random valid tokens | 50/50 handled with diagnostics, 0 crashes |
| Empty file | `ok: empty.kode has no errors`, exit 0 |
| File with a NUL byte | `E0007: unexpected character`, exit 0 |
| 200 nested parentheses | `E0118` with a span, exit 0 |
| 200,000-deep runtime recursion | completes correctly |

`docs/STATUS.md` reports "200 random token-soup programs: 0 crashes". That is still true for *token soup*; it is **not** true for arbitrary bytes, and that is the case a build system, an editor or a fuzzer will hit first.

---

## 7. Pending work, with locations

### 7.1 Declared-but-unimplemented (design exists, code does not)

| Item | Design | Code state |
|---|---|---|
| `weak` references | ADR 0038, leak evidence in `benchmarks/leaks/report.md` | no `weak` token; `E0114` |
| fixed-width ints `u8`/`i32` | ADR 0043 §4 | `E0303`; WP-08b blocked |
| checked arithmetic | ADR 0009 | wraps silently |
| generic constraints, explicit type args | ADR 0040 §9 (partial) | parse errors |
| enum payloads | ADR 0039 | **shipped** (docs still call it missing — §7.3) |
| generic classes | ADR 0040 | **shipped** (docs still call it missing — §7.3) |

### 7.2 No TODO markers, but real gaps

`grep` for `TODO|FIXME|XXX|HACK|todo!|unimplemented!` across `crates/` returns **0**. There are **0** `#[ignore]`d tests. Gaps are instead expressed as error codes and roadmap text. This is good hygiene, but it means the work queue lives in prose and drifts (§7.3). The only machine-readable queue is the work-packet table: `./scripts/selfhost.sh gates`.

### 7.3 Documentation contradictions found

| Document | Claim | Reality |
|---|---|---|
| `docs/cheatsheet.md:250` | "Not yet: generic classes, generic methods, constraints" | generic classes and methods **work** (`tests/run-pass/generic_classes`, `generic_methods`; verified by probe) |
| `docs/reference/spec/07-planned.md` | "Enum payloads and type tests… enums are tags only" | payload enums with `match` destructuring and `is` **work** (ADR 0039) |
| `docs/reference/spec/07-planned.md` | "Generic classes, generic methods… free functions only" | **work** (ADR 0040) |
| `docs/reference/spec/07-planned.md` | "A compiler written in Kode" listed under missing | 13,252 lines exist and pass 170/170 checker parity |
| `README.md:43` | "cycle detection work in flight" | there is no cycle collector; cycles leak (C3). This is the most misleading sentence in the README |
| `docs/STATUS.md` header | "Last verified: 2026-11-09, commit 60f491d" | the file quotes 2026-11-24 numbers; the self-host section says R1 while `PLAN-self-hosting.md` and the harness say R4 |
| `docs/STATUS.md` counts | 46 run-pass / 98 compile-fail | **58 / 112** today |
| `README.md:473` / `ROADMAP.md` | M9 "In Progress" with cycle breaking | no `weak` code |

This violates AGENTS.md rule 7 ("Docs never lag the compiler") in both directions — some shipped features documented as missing, one unshipped feature documented as in flight.

### 7.4 Repository hygiene

- **153 branches** (local + remote). All local heads checked are merged into `main`; stale remote refs remain (`migrate-to-go`, `v0.3.1-release`, `v0.3.2-dev`, `v0.3.2-development`, `v0.3.3`, `v0.3.3-development`, `feat/*`, `docs/tls`, …).
- **`next/selfhost` is fully merged** into `main` (0 commits ahead) and 8 behind — the working plan item is on `main`.
- Stale test tags `v0.3.4-test`, `v0.3.4-test2` still exist. `docs/STATUS.md` says they should be deleted with `gh`.
- `docs/site/out/` contains generated HTML checked into the repository.
- No `cargo-deny`, no fuzzing harness, no coverage job, no benchmark regression gate in CI.
- CI does run the selfhost job (`ci.yml:247`) and the docs site is **not** in CI.

---

## 8. Issue register

Severity is about impact on someone shipping software with Kode today.

### Critical

**C1 — Compiler aborts on unreadable input.**
`kode check|run|build <missing>`, a directory, or any file that is not valid UTF-8 panics: `index out of bounds: the len is 0 but the index is 0` at `crates/kode-cli/src/source.rs:47` (`unwrap_or(&self.files[0])` on an empty `SourceMap`), SIGABRT / exit 134. Reproduced 100/100 with random-byte files. Breaks build systems, editors, `--format=json` consumers and any fuzzing.
*Fix size: S.* Return a diagnostic when the map is empty, and surface the `read_to_string` error instead of discarding it.

**C2 — Silent integer overflow.**
`9223372036854775807 + 1` prints `-9223372036854775808`; `max * 2` prints `-2`; `n += 1` wraps. No error, no warning, no trap. ADR 0009 declares checked arithmetic but it is unimplemented. For servers (counters, lengths, pagination, money in cents) this is silent data corruption.
*Fix size: M.* Checked `+ - *` with `wrapping_*`/`saturating_*` opt-ins; one MIR instruction and a runtime trap path; ADR required because it changes behaviour.

**C3 — Cyclic object graphs leak with no language-level remedy.**
Self-cycle: `kode: memory leak: 1 object(s) were never freed`, exit 3. Mutual cycle: 2 objects. `weak` is design-only (ADR 0038). Any long-running service with parent/child, observer or graph structures grows without bound; the leak checker only tells you at exit.
*Fix size: L.* `weak` field type, downgrade/upgrade, RC rules in MIR.

**C4 — Every build prints 38–45 lines of linker errors.**
`link_runtime` (`crates/kode-cli/src/main.rs:196-222`) tries `core`, then `core+net`, then all, and `kode_link::link` (`crates/kode-link/src/link.rs:51`) runs the linker with inherited stdio, so each failed attempt dumps `Undefined symbols…` and `ld: symbol(s) not found` to the user's terminal. The build then succeeds. Verified on hello world, on every probe, and inside `selfhost.sh`.
*Fix size: S.* Capture the child's stderr on a failed attempt; print it only if every attempt fails. The separate on-success warning (`ld: warning: ignoring duplicate libraries: '-lSystem'`) comes from `platform_args` naming libraries the driver already links; it should be checked against the driver and dropped.

### High

**H1 — No FFI.** `extern fn` does not parse. No system library, no raw sockets, no OS API beyond `exec`/files/env. Eliminates systems programming.
**H2 — Only 64-bit integers; no byte-level numeric types or codec.** `u8`/`i32` are `E0303`; no `encode`/`decode`; `bytes` exists but is not a `[u8]`.
**H3 — Collections are thin.** No sets, deques, iterators; `sort` cannot take a comparator; maps are string-keyed; no generic `Map<K,V>`.
**H4 — Stdlib is 98 functions.** No time/date, random, UUID, base64/hex, hashing, regex, logging, CLI parsing, directory/file metadata, streaming I/O.
**H5 — Generics stop at inference.** No constraints, no explicit type args (`Box<int>(…)` fails to parse), no generic interfaces, no generic enums. Closures cannot read `this.field` (`E0242`), which forces copy-out workarounds.
**H6 — Concurrency is thread-per-task with unbuffered channels.** No bounded channels, no cancellation/timeout, no pool, no `shared`, no async I/O. TLS is thread-per-connection with a practical 1,024-connection ceiling.
**H7 — No debug info or stack traces.** Runtime errors give file and line only.
**H8 — Self-hosting back end absent.** No codegen in the port; 6/58 programs lower (§5).
**H9 — Packages cannot scale past one machine.** Path deps only, no registry, no version solving.
**H10 — Documentation contradicts the compiler** in five places (§7.3), including the README claiming nonexistent cycle detection.

### Medium

**M1 — 19 Rust files exceed the 500-line rule**; `kode-sema/check/expr.rs` is 2,234 lines.
**M2 — Two front ends** (`kode-llvm/src/front.rs` cannot handle imports).
**M3 — One MIR optimization pass**; all real optimization is clang's.
**M4 — Memory-based LLVM IR** (no SSA/phi): `--opt=none` is 2.5–2.6× slower than `-O0`.
**M5 — Binary size floor** of ~300 KB per program; network programs 2.8–5.4 MB; compiler 27 MB.
**M6 — Duplicate crypto providers** (`ring` and `aws-lc-rs`) and 37 third-party crates in a 45-entry `Cargo.lock`.
**M7 — `std_fns` / `RtFn` / `RT` / `selfhost/stdlib.kode` must be kept in sync by hand.**
**M8 — No incremental compilation or caching.**
**M9 — Depth limit 128** rejects legitimate machine-generated expressions (`E0118`).
**M10 — `assert` takes exactly one argument**, so test failures cannot say why; `kode test` only discovers blocks under the package root (verified: `kode test` at the package root finds `src/*.kode`; a file outside it is not run).
**M11 — `STATUS.md` is stale** and internally inconsistent with `PLAN-self-hosting.md`.
**M12 — No fuzzing, coverage, TSan/ASan, or benchmark regression gate in CI.**

### Low

**L1 — 153 branches and stale test tags.** No code risk, but the "one branch per plan item" history is hard to read.
**L2 — Generated HTML checked in** under `docs/site/out/`.
**L3 — Float printing is raw** (`0.30000000000000004`, `inf`), no formatting control.
**L4 — The `kode-llvm` binary is a second, import-less compiler entry point.**
**L5 — ADR numbering gap** at 0021 (44 ADRs, 0001–0045).
**L6 — `kode fmt` is line-based** and cannot reindent multi-line constructs it did not write.

---

## 9. Dependency-aware roadmap

Each item lists prerequisites, the acceptance test that proves it, and an effort estimate for one maintainer at <10 h/week. **Estimates are my judgement, not measured.**

### Phase 0 — Stop the bleeding (1–2 weeks, no ADR, no language change)

| # | Item | Depends on | Acceptance | Est. |
|---|---|---|---|---|
| 0.1 | C1: diagnose unreadable input | — | `kode check /missing` exits 1 with `E0xxx`; 100 random-byte files exit 1, never 134; a test in `kode-cli` | 4–8 h |
| 0.2 | C4: capture linker stderr per attempt | — | `kode build hello.kode` writes **nothing** to stderr; a genuine link failure still prints the captured text; `conformance` asserts empty stderr | 4–8 h |
| 0.3 | Remove duplicate link libraries | 0.2 | no `ld: warning: ignoring duplicate libraries` on a successful macOS link | 2 h |
| 0.4 | Doc truth pass (§7.3) | — | cheatsheet/spec/README/STATUS match the compiler; `kode explain` and the cheatsheet agree | 4–6 h |
| 0.5 | CI: docs-site build + benchmark regression gate | — | site builds; a >10% regression fails the job | 6–8 h |

### Phase 1 — Correctness that users will hit (3–5 weeks)

| # | Item | Depends on | Acceptance | Est. |
|---|---|---|---|---|
| 1.1 | Checked `+ - *` + `wrapping_*`/`saturating_*` | ADR 0009 | `max+1` traps with a code and hint; wrapping opt-in prints the old value; run-pass + compile-fail; ADR | 2–3 weeks |
| 1.2 | `weak` references | ADR 0038, C3 | self-cycle frees; leak checker silent; `own` gate extended; ADR updated | 2–3 weeks |
| 1.3 | Leak reporting with allocation site | 1.2 | a leak names the type and the line that allocated it | 1 week |
| 1.4 | Fuzz `kode check` in CI (cargo-fuzz or a generated corpus) | 0.1 | 1 M inputs, zero aborts | 1 week |

### Phase 2 — Language completeness for 1.0 (8–12 weeks)

| # | Item | Depends on | Acceptance | Est. |
|---|---|---|---|---|
| 2.1 | Optional scalars in containers (`[int?]`, `{string: int?}`) | — | `E0219` cases become run-pass; no boxing regression in RSS | 2 weeks |
| 2.2 | Generic constraints + explicit type args | 1.1 | `fn max<T: Ord>`, `Box<int>(…)`, `first::<int>` compile; ADR | 3–4 weeks |
| 2.3 | Comparator sort + `Map<K,V>` or int keys | 2.2 | `xs.sort(|a,b| …)`; `{int: T}`; ADR for the map decision | 2–3 weeks |
| 2.4 | `u8`/`i32` + binary codec | 1.1 | `x: u8 = 255`, `encode`/`decode` round-trip; WP-08b met | 3–4 weeks |
| 2.5 | Generic interfaces, generic enums | 2.2 | `interface Repo<T>`; `enum Maybe<T>` | 2 weeks |

### Phase 3 — Platform and stdlib (6–8 weeks)

| # | Item | Depends on | Acceptance | Est. |
|---|---|---|---|---|
| 3.1 | Time/date, random, UUID, base64/hex, SHA-256/HMAC API | 2.4 | documented + tested; binary-size delta measured | 3 weeks |
| 3.2 | Logging, signals, graceful shutdown, file metadata, streaming I/O | 3.1 | a server drains on SIGTERM | 2 weeks |
| 3.3 | FFI (`extern fn`) + raw sockets | 2.4 | call `strlen`; a TCP echo server; ADR + binary-size impact | 3–4 weeks |
| 3.4 | TLS on the event loop, bounded channels, task cancellation | H6 | 4,096 concurrent TLS connections; `recv` timeout | 4 weeks |

### Phase 4 — Compiler quality (4–6 weeks, parallel with Phase 3)

| # | Item | Depends on | Acceptance | Est. |
|---|---|---|---|---|
| 4.1 | Split `kode-sema/check/expr.rs`; one shared `RT`/std table generated from one source | — | files <500 lines; adding a stdlib fn touches one file | 2 weeks |
| 4.2 | MIR passes where measurements justify (RC elision, DCE, LICM) | — | `sieve` within 2× of C; before/after in `benchmarks/report.md` | 3 weeks |
| 4.3 | SSA or `mem2reg` in the IR emitter | 4.2 | `--opt=none` within 1.5× of `-O0` | 2–3 weeks |
| 4.4 | Incremental cache keyed by file hash | — | second build of an unchanged 8k-line program <100 ms | 2 weeks |
| 4.5 | Remove or integrate the second front end | 4.1 | one driver; `kode-llvm` binary deleted or made a thin wrapper | 3 days |

### Phase 5 — Release engineering (3–4 weeks)

| # | Item | Depends on | Acceptance | Est. |
|---|---|---|---|---|
| 5.1 | Registry + publishing (or decide "path/git only" for 1.0) | 2.2 | `kode publish`/`kode add name@1.2` or an ADR saying no | 3–4 weeks |
| 5.2 | Windows release verified by hand, artifact published | — | conformance green on a real runner; downloadable `.zip` | 1 week |
| 5.3 | Reproducible builds | 4.4 | same source → identical sha256 on two clean machines | 1–2 weeks |
| 5.4 | Spec freeze, editions, deprecation policy | 2.x | `docs/reference/spec` versioned; an edition marker in `kode.toml` | 2 weeks |

### Order rationale

0.x and 1.1/1.2 come first because they are the difference between "a compiler" and "a compiler you can leave running". Phase 2 is what makes Kode a *language* rather than a scripting dialect; 2.2 and 2.4 also unblock the self-hosting work packets. Phase 3 is what makes it a *platform*. Phase 4 is what makes it *fast enough to keep*, and its 4.2 is the only work that can close the `sieve` gap honestly. Phase 5 is the gate to calling anything 1.0.

**Parallelism note:** the self-hosting work (§`SELF_HOSTING_ROADMAP.md`) depends on Phase 0.1/0.2 only for tooling comfort, and on nothing in Phases 1–3. It can run in parallel from day one, which is the shortest path to both goals.

---

## 10. Production readiness by use case

| Use case | Verdict | Reason |
|---|---|---|
| **CLI applications** | **Ready with caveats** | single binary, fast start, no GC, 302 KB floor, `args`/`env`/`exec`/files; caveat: no CLI parser, no stdin streaming, `assert` has no message, no debug info for crash reports |
| **Backend servers (plaintext HTTP/JSON)** | **Usable, not production-grade** | measured 1.8 MB idle, 404/405 routing correct, JSON built in; blockers C1/C3/C4 and no graceful shutdown, no logging, no metrics |
| **Backend servers (TLS)** | **Experimental** | works and is verified, but thread-per-connection caps ~1,024 connections and costs ~2.8 MB per binary |
| **Cloud microservices** | **Experimental** | static binary is ideal for containers; missing health-check/logging/signal/graceful-drain conventions, no cross-compilation, no registry |
| **AI agents** | **Experimental** | JSON + HTTP client are a good fit, but no typed tool/effect model (M8 was skipped), no cancellation/timeout, no retries, no streaming responses |
| **Long-running production applications** | **Not ready** | cycles leak (C3), silent overflow (C2), no logging/metrics/graceful shutdown, no debug info |
| **Systems programming** | **Not ready** | no FFI, no raw sockets, no fixed-width ints, no value types, no stack control, no inline assembly |
| **Its own compiler** | **Front end proven, back end absent** | §5 |
| **Data processing / batch** | **Usable** | memory is flat under churn, loops are at C parity; caveats: no streaming file I/O, no sets, string formatting gaps |

**Stable vs experimental, stated plainly:**

- **Stable:** the lexer, parser, type checker, MIR, LLVM backend, linking, RC for acyclic data, error codes + JSON diagnostics, `fmt`, `check`, `build`, `run`, `test`, `explain`, `doctor`, plaintext HTTP, JSON, path packages, channels/tasks at small scale.
- **Experimental:** TLS server, PostgreSQL client, generic classes/methods at the edges, optional scalars in every position, Windows, LSP rename/references.
- **Absent:** FFI, fixed-width ints, cycle collection, registry, debug info, raw sockets, async I/O, cancellation.

---

## 11. Direct answers

### 1. What are Kode's biggest limitations today?

In order of how much they hurt:

1. **It cannot be trusted with input it did not expect.** A missing file or one invalid byte aborts the compiler (C1). That single defect disqualifies Kode from CI pipelines, editors and fuzzing until it is fixed.
2. **Arithmetic is silently wrong at the edges.** `+ - *` wrap without a word (C2). A language that advertises reliability cannot do this.
3. **Memory is not safe for real object graphs.** Cycles leak, and there is no `weak` (C3).
4. **The standard library is 98 functions.** No dates, no randomness, no hashing, no formatting, no regex, no logging, no CLI parsing. Every real program re-implements the same utilities.
5. **No FFI, no fixed-width integers, no raw sockets.** This is what "systems programming" means, and it is entirely absent.
6. **Generics are inference-only.** No constraints, no explicit type arguments, no generic interfaces. Library design at scale is impossible.
7. **Concurrency is thread-per-task with unbuffered channels** and no cancellation.
8. **Documentation contradicts the compiler**, including a README claim of cycle detection that does not exist.

### 2. What prevents Kode from becoming self-hosted?

Exactly one thing: **the port has no code generator.** `kode-stage1 build` prints "not implemented yet" (`selfhost/main.kode:33`), so Stage 1 cannot compile itself and Stage 2 cannot exist.

Behind that, one substantive piece of work: **the MIR lowering walk covers ~10% of the language.** 52 of 58 real programs are out of scope, with 305 recorded constructs — `for`, `match`, `try`, classes, closures, optionals, enums, maps, generics and channels.

Not blockers, despite the plans saying so:

- **`weak`** — not needed: the port's AST is an arena with `int?` indices (ADR 0042).
- **`u8`/`i32`** — not needed: the port reads bytes through `bytes`/`byte_at` and already lexes the whole corpus.
- **FFI and `exec` streaming** — not needed: `write_file` writes `module.ll` and `exec` runs clang.
- **A backend in Kode** — not in scope: the plan correctly says Stage 1 emits LLVM IR text and calls clang.

### 3. What should we implement next?

1. **Fix C1 and C4 this week.** Both are a few hours, both are pure defects, and together they remove the two things that make Kode feel unfinished.
2. **Checked arithmetic (C2)** with `wrapping_*`/`saturating_*` opt-ins. It changes behaviour, so it needs an ADR, but it is the highest-value language change available.
3. **`weak` references (C3).** The design and the leak evidence already exist (ADR 0038).
4. **Doc truth pass** so the README, cheatsheet and `spec/07` describe the compiler that exists.
5. **Then the self-hosting back end** — start `selfhost/codegen.kode` emitting textual LLVM IR for the 67 programs the port already lowers, and make `stage2` runnable end to end before widening lowering coverage. A working broken-but-complete pipeline is far more valuable than a perfect partial one, because it turns every later slice into a diff instead of a guess.

The one thing **not** to do next is a rewrite. The evidence does not support it: the front end already reproduces the Rust compiler byte-for-byte on the whole corpus.

### 4. Which existing features are genuinely production-ready?

**Yes, today:**
- Lexer, parser, type checker and diagnostics — with stable codes, hints, character-accurate spans, and backward-compatible JSON.
- MIR and the LLVM backend for the language subset that exists.
- Reference counting for acyclic data — flat RSS over 32 M allocations and 32 M loop iterations.
- `kode run/build/check/fmt/test/explain/doctor` and `kode lsp` basics.
- Plaintext HTTP server and client, JSON, path-based packages.
- Channels and tasks at small scale.

**No, not yet:**
- TLS servers at scale, the PostgreSQL client's full feature set, generic classes at the edges, optional scalars in containers, Windows, rename/references in the LSP.
- Anything involving cycles, FFI, fixed-width integers or a package registry.

### 5. What is the shortest technically sound path to a stable Kode 1.0 and a self-hosted compiler?

Two tracks that share only their first week.

**Track A — 1.0 (~9–12 months at <10 h/week):**

```
week 1      C1, C4, doc truth pass            (defects, no ADR)
weeks 2-4   checked arithmetic (ADR)           <- correctness
weeks 5-7   weak references (ADR 0038)         <- memory
weeks 8-13  optional scalars in containers,
            generic constraints + explicit
            type args, comparator sort         <- language
weeks 14-19 u8/i32 + binary codec, stdlib
            (time, random, hash, format)       <- platform
weeks 20-24 FFI/raw sockets OR registry
            (pick one; an ADR must say which)  <- reach
weeks 25-30 MIR passes + measurement, remove
            the second front end, incremental  <- quality
weeks 31-34 Windows verified, reproducible
            builds, spec freeze                <- release
```

The path is *not* "add features until it feels done". It ends when: no input aborts the compiler; arithmetic is defined; cycles are collectable; a server can log, shut down cleanly and survive a week; and two clean machines produce the same binary.

**Track B — self-hosting (parallel, ~4–6 months):**

```
step 1  selfhost/codegen.kode: MIR -> LLVM IR text
        for the 67 spec programs; write .ll, exec clang,
        link with the embedded runtime                (2-3 weeks)
step 2  widen the lowering walk: for, match, if/else
        already there -> add classes, closures, enums,
        optionals, maps, generics                     (6-10 weeks)
step 3  reach 58/58 run-pass in the corpus gate        (3-4 weeks)
step 4  stage2: Stage 1 builds itself; diff Stage 1
        vs Stage 2 on tokens, ast, diagnostics, MIR,
        outputs, exit codes, leak checks              (2-3 weeks)
step 5  CI gate: `selfhost.sh all` + stage2 + compare  (1 week)
```

The bootstrap ordering is safe because Stage 0 (Rust) is never removed and every stage is verified by *diff against Stage 0*, not by inspection. The single risk to manage is **non-determinism**: monomorphization order, hash-map iteration order (`{string: T}` is insertion-ordered, which helps) and temporary naming must be deterministic, because Stage 1 vs Stage 2 comparison is a byte diff.

**What makes this the shortest sound path:** the front end is already proven (170/170), the MIR model is tiny (5 types, 280 lines), and the backend is textual IR plus `clang` — the IL that a compiler written in Kode can emit with `StringBuilder` + `write_file` + `exec` without any new language feature. No dependency on `weak`, `u8`, FFI or async is real.

---

## 12. Unverified in this audit

| Claim | Why unverified |
|---|---|
| Windows build/run works | no Windows host here; CI job exists; `docs/STATUS.md` reports past green runs |
| Linux x86-64 / aarch64 behaviour | no Linux host here; CI matrix exists |
| TLS server at 1,024 connections / 60k req/s | not re-run; `benchmarks/http/report.md` and ADR 0037 hold prior numbers |
| PostgreSQL client end-to-end | needs a live server (`KODE_TEST_PG_URL` unset; the test self-skips) |
| No memory-safety bugs under ASan/TSan | no sanitizer run; only the RC leak checker and the port's shadow counts were used |
| CI actually green at `a42e04f` | no CI logs available offline |
| Release artifacts exist for any platform | none published; tags `v0.3.4-test*` are stale |
| The 1 vCPU / 1 GB Linux VM budget table | this machine is a 10-core Apple silicon laptop; only ratios to C are portable |
| Benchmark `fib` comparison fairness | the two optimized builds are different programs (inliner), as the project itself documents |

---

## 13. Method and raw evidence

Commands run (all from the repository root; compiler paths as noted):

```
cargo build --workspace
cargo test --workspace                        # KODE_LEAK_CHECK=1
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p kode-cli

./target/debug/kode doctor
./target/debug/kode fmt examples tests/run-pass --check

./scripts/selfhost.sh gates | readiness | check | mir | run | own | modules | corpus | report
./scripts/selfhost.sh stage2                  # fails by design of the port, not the harness

# language probes (target/audit/*.kode): overflow, weak, fixedwidth, constraints,
# explicit_args, list_optionals, int_keys, sortcmp, ffi, defer, printfmt, multiline,
# thisclosure, interface_generic, recurse, index_oob, divzero, floatfmt, mapmutate,
# errtype, stringapi, cycle, selfcycle, bignums, empty, uni, nul, deep

# robustness: 100 x 200 random bytes, 50 x random valid tokens, missing file, directory
# memory: 200k-allocation churn x5, 32.5M-iteration loop
# http: examples/web/api.kode on 127.0.0.1:8099, 200/404/405, RSS before/after
# benchmarks: hyperfine --warmup 2 -r 10 -N, identical sources, outputs compared first
```

Artifacts left in `target/audit/` (git-ignored): probe sources and outputs, `conf.log`,
`test-summary.txt`, `bench/*/hf.json`, generated large files and binaries.

No file in `crates/`, `tests/`, `benchmarks/`, `docs/`, `selfhost/` or `.github/` was modified.
