# Production architecture: assessment and roadmap

Status: **proposal for approval.** This document changes no compiler, runtime,
ABI or language behaviour. It records what Kode has today, the limits that stop
it being production-ready, a target architecture, and staged migration gates.
Nothing below may be implemented until the maintainer approves the direction and
each stage's gate.

Audit basis: `main` at `93e7d0d` (2026-12-10). Every number here came from the
tree, a command in this session, or a document named beside it.

---

## 1. Executive summary

Kode already has the hard parts of a real compiler: a typed front end, MIR, an
LLVM backend, a small runtime, stable error codes, leak-checked conformance, and
a self-hosted front end compared byte for byte. It is not production-ready, and
the blockers are mostly in the memory model and the tooling surface, not in the
pipeline shape.

Three decisions carry the target design:

1. **Owned by default, shared by choice.** Ordinary heap values become unique
   values with value semantics, moved on transfer, destroyed deterministically at
   their last use. Reference counting becomes an explicit `Shared<T>` for graphs
   and concurrent sharing, not the default for every value.
2. **Borrows are inferred.** A non-lexical, region-inferred borrow checker with
   no lifetime syntax in ordinary code. A signature surfaces a borrow only where
   a reference escapes its scope, and then names a parameter, not a lifetime.
3. **Safety is a compiler gate, not a convention.** MIR ownership verification,
   sanitizers, fuzzing, a borrow-checker accept/reject corpus, and a versioned
   ABI marker become release gates.

Recommended path: a **hybrid, staged migration** (Approach C of
`MEMORY_SAFETY_AUDIT.md`) that keeps today's programs working through a legacy
mode and moves new code to the stronger model by edition. A full rewrite is not
required and is rejected.

---

## 2. What exists today (measured)

### 2.1 Pipeline

`syntax → sema → MIR → textual LLVM IR → clang → link`, one native binary per
program, runtime archive embedded in `kode`. No VM, no GC, no shared runtime.
`kode mir`, `kode tokens`, `kode ast`, `kode check --format=json` expose stages.

### 2.2 Memory model

- Every heap value starts `[rc][kind]`; class instances use a 40-byte base
  `[rc][kind][refmask][weakmask][weak_rc][fields...]`.
- MIR inserts `retain`/`release`; parameters are borrowed; assignment, storage and
  return take ownership; every function has one exit that releases locals.
- `retain`, `release` and weak upgrade use compare-and-swap loops (fixed since
  `MEMORY_SAFETY_AUDIT.md` M5).
- `weak` fields are implemented (`selfhost` and runtime); strong cycles still leak
  by design (`benchmarks/leaks/`).
- `refmask` is one `i64`, so a class is capped at 63 fields. `E0237` rejects a
  class with more than 63 fields at check time, which prevents the old 64th-field
  leak and the 65-field shift panic in `MEMORY_SAFETY_AUDIT.md` (M2, M3); the
  remaining issue is the cap itself, not a reachable memory bug.

### 2.3 ABI

- `RUNTIME_ABI = "0006"`; the layout tag is
  `kode-layout/abi=0006/list=list-v1/len=16/cap=24/data=32/hdr=16`.
- The tag covers the list layout and the 16-byte header. It does **not** cover
  the class-instance base (changed from 24 to 40 bytes) or the weak fields. A
  stale archive with the old class layout passes the check. This is a real
  versioning gap, not a theoretical one: an embedded runtime had to be rebuilt by
  hand during the weak work because the tag did not catch it.

### 2.4 Language and errors

- Types: `int`, `float`, `bool`, `string`, `bytes`, lists, maps (string keys),
  classes, interfaces, enums with payloads, generics (inference only), optionals,
  closures, tasks, channels.
- Errors: pending-error slot (ADR 0012), `throw`/`try`/`catch`/`finally`, stable
  codes (99 in `docs/errors/index.md`), `kode explain`, `--format=json`.
- Concurrency: `spawn`/`await`, `Channel<T>`, atomic RC when the first task
  starts, one thread per task, no shared classes, no cancellation.
- Missing: checked arithmetic, fixed-width ints, generic constraints, explicit
  type arguments, map keys other than string, generic interfaces, C FFI, debug
  info (DWARF), cycle collection.

### 2.5 Tooling and agents

- `kode check|build|run|test|fmt|explain|mir|lsp|doc|doctor`; `--format=json`
  emits `{severity, code, message, file, line, column, end_column, help}`.
- LSP has hover, completion, symbols, formatting and navigation, but navigation
  is **text-based** (`lsp/nav.rs` scans source text), not an AST/type index.
- No machine-readable project model, no structured API doc output, no MCP
  interface, no versioned diagnostic schema, no agent end-to-end test.

### 2.6 Performance and size (from `benchmarks/report.md`, macOS arm64)

| Program | Kode | C `-O2` | Ratio |
|---|---:|---:|---:|
| fib | 4 ms | 59 ms | 0.07x (MIR inlining; not a language comparison) |
| loop_mod | 12 ms | 12 ms | 1.00x |
| sieve | 31 ms | 13 ms | 2.41x |
| mandel | 13 ms | 11 ms | 1.15x |
| collatz | 204 ms | 153 ms | 1.33x |

Measured here, `--release`, after `strip`, macOS arm64:
`examples/hello.kode` = 301,760 B (~295 KB); `examples/api.kode` = 436,248 B
(~426 KB). Both are under the 1 MB budget. `PLAN-v1.md`'s 1,077,600-byte figure
is stale or refers to a TLS-linked program; it needs one measurement per class of
program, not one number.

### 2.7 Self-host

The port matches the Rust front end: `parse` 183/183, `check` 187/187,
`mir` 67/67, `corpus` 8/8 in scope (57 recorded out of scope). It has no code
generator, so Stage 1 cannot build Stage 2.

### 2.8 Verification

`cargo test --workspace` (leak-checked), clippy, fmt, the self-host gates and the
size gate are green. There is **no ASan/TSan/LSan, no Miri, no fuzzing and no
ownership-balance verifier** in CI.

---

## 3. Limitations and migration risks

| # | Limit | Evidence | Severity |
|---|---|---|---|
| A1 | Strong cycles leak; `weak` only makes them avoidable | `benchmarks/leaks/report.md`, ADR 0038 | High (by design; must be documented) |
| A2 | Classes are capped at 63 fields by `E0237`; the `i64` mask does not scale | §2.2; `1 << i`, `min(63)` | Medium |
| A3 | ABI tag does not cover class layout or weak fields | §2.3 | High |
| A4 | RC on every heap value costs time and bytes | §2.2; +16 B per instance | Medium |
| A5 | No MIR ownership verifier; lowering bugs reach LLVM | audit M7 | High |
| A6 | No sanitizer/fuzz gate | §2.8 | High |
| A7 | Silent integer overflow | ADR 0009, proposal §1 | High |
| A8 | LSP navigation is text-scanned, not semantic | `lsp/nav.rs` | Medium |
| A9 | No machine-readable project/API model; no MCP | §2.5 | Medium |
| A10 | Every task is a thread; no cancellation; no shared classes | spec 12, STATUS | Medium |
| A11 | No DWARF/backtraces/coverage | STATUS | Medium |
| A12 | No C FFI ownership boundary | STATUS | Medium |
| A13 | Windows pack never run natively | `docs/platforms.md` | Medium |
| A14 | Docs/measurements drift (binary size) | §2.6 | Low but trust-eroding |

Migration risks:

- Changing default heap semantics is source-breaking. It needs an **edition**, a
  legacy mode, and a codemod, not a flag on every file.
- The ABI must be versioned per layout. Any layout change bumps the marker and
  refuses a mismatched archive.
- Interfaces, closures, tasks and channels are where ownership facts are lost;
  they must carry explicit ownership contracts or the model leaks back into RC
  everywhere.
- Self-host parity means every semantic change lands twice. Each stage must keep
  the `selfhost` gates green or the port drifts.

---

## 4. Target architecture

### 4.1 Principles

1. Safe code has no undefined behaviour. Unsafe is an explicit, audited block.
2. Ownership is the default; sharing is visible and paid for only when used.
3. No required lifetime annotations in ordinary code.
4. Destruction is deterministic; no tracing collector is required for v1.
5. The compiler proves safety; documentation never substitutes for a check.
6. Every optimization and size claim has a benchmark.

### 4.2 Memory model: owned by default, shared by choice

Four ownership categories, most of them inferred:

| Category | Written as | Semantics | Cost |
|---|---|---|---|
| Unique | `T` (default for heap values) | value semantics, moved on transfer, destroyed at last use | none at run time |
| Borrow | implicit; `mut` at the call site for exclusive use | no copy, no ownership transfer; checked by the borrow checker | none |
| Shared | `Shared<T>` | reference counted, atomic, destroyed at last release | one count per value |
| Weak | `Weak<T>` | non-owning link into a `Shared<T>` graph | one weak count |

Rules:

- **Moves instead of copies.** Assigning or passing a unique heap value moves it.
  Using a moved value is a compile error (`E05xx` family). Scalars are `Copy`.
- **Borrows are inferred.** Function parameters borrow by default; `mut` marks an
  exclusive borrow. The checker computes non-lexical lifetimes by last use. No
  `'a` syntax exists in ordinary signatures.
- **Escape is visible.** Returning a reference is not allowed by default; return an
  owned value. A function that must return a borrow writes `borrow x` in its
  signature, which ties the result to `x`. That is the only lifetime-like syntax,
  and it names a parameter, not a region variable.
- **Regions are inferred for locals.** A local that never escapes is a candidate
  for stack allocation or a region; escape analysis decides. This is where most of
  the RC overhead disappears.
- **Shared graphs are explicit.** A tree whose children point at a parent uses
  `Shared<Dir>` for the strong edge and `Weak<Dir>` for the back edge. Reading a
  `Weak<T>` yields `T?`; a dead target is `none`, never a use-after-free.
- **Arena for compiler-shaped graphs.** `Region<T>` / `Arena<T>` is a library
  type with borrows scoped to the region. It is not a language primitive and does
  not replace `Shared` for general graphs.
- **Unsafe boundary.** `unsafe { ... }` is the only place raw pointers and C FFI
  live. An `extern` declaration states ownership (`borrow`, `move`, `out`) and the
  compiler checks every call against it.

Lifetime inference is honest about its limit: full inference for every program is
not decidable. The proposal covers locals, temporaries, non-escaping borrows and
monomorphized generics automatically; an escaping borrow is written as
`borrow param`, which is a small, local annotation, not a lifetime system.

### 4.3 Deterministic destruction

- Unique values drop at their last use in reverse declaration order; `defer` and
  `finally` run on every exit.
- Shared values drop at the last release; destruction is synchronous and does not
  pause other threads.
- Cycles in strong `Shared` edges are still a leak. The rule stays: use `Weak`
  for back edges, or a `Region` for a graph that is freed at once. The docs must
  say "cycle-avoiding", never "cycle-safe", until a collector exists (none is
  planned for v1).

### 4.4 Safe concurrency

- Auto traits `Send` and `Sync`. A value that is not `Send` cannot cross a task
  boundary; a shared mutable value must be a `Mutex<T>`/channel, not a bare
  `Shared<T>`.
- Structured concurrency: `spawn` inside a `scope`; the scope joins its tasks.
  `detach` is an explicit opt-out. This replaces "every task is a thread that may
  outlive its creator".
- Channels transfer ownership; bounded channels and cancellation are part of the
  model, not later add-ons.
- A thread pool is the default executor; one OS thread per task becomes a fallback.

### 4.5 Errors

Keep ADR 0012 (pending slot, no unwinding) because it is small, predictable and
keeps RC cleanup exact. Add, in order:

1. `?` propagation on a catchable failure, desugared to the existing error jump.
2. Typed error values (`Error` already exists) and exhaustive `match` on codes.
3. `throws` summaries in signatures for documentation and tooling, not for
   control flow.

Do not introduce exceptions with unwinding, and do not add a second error
mechanism without removing the first.

### 4.6 Language surface

- Keep the small syntax and the existing style (ADR 0004).
- Add inference where it removes noise (generic arguments, optional narrowing).
- Add generic constraints and explicit type arguments, both monomorphized.
- Add exhaustive pattern matching: or-patterns, guards, ranges, `let`
  destructuring.
- Async stays `spawn`/`await` plus structured scopes; no function colouring.
- No inheritance (ADR 0006). Interfaces and generics cover the use cases.
- Checked arithmetic on `+ - *` by default, with wrapping operators as opt-in.

---

## 5. Tooling and the agent interface

The goal is that an agent can understand, build, test, debug and document a
project using stable interfaces, with **no AI dependency in the compiler or
runtime**.

### 5.1 Versioned diagnostics

`kode.diagnostics.v1`, additive within the major version:

```json
{
  "schema": "kode.diagnostics.v1",
  "severity": "error",
  "code": "E0205",
  "message": "...",
  "file": "src/main.kode",
  "range": {"start": {"line": 3, "column": 5}, "end": {"line": 3, "column": 9}},
  "help": "...",
  "notes": [{"message": "...", "range": null}],
  "fixes": [{"title": "...", "edits": [{"file": "...", "range": {...}, "text": "..."}]}]
}
```

Rules: deterministic order, `--color=never` honoured, every code documented, every
error has a help line, no panic on malformed input, stable exit codes.

### 5.2 Commands and machine-readable output

| Command | Machine output |
|---|---|
| `kode check --format=json` | diagnostics v1 |
| `kode build --format=json` | artifact path, size, timings, warnings |
| `kode project --format=json` | manifest, compiler version, targets, source roots, deps, lockfile, artifacts |
| `kode explain --format=json` | code, title, cause, fix, examples |
| `kode doc --format=json` | structured API model (items, signatures, docs) |
| `kode mir --format=json` | CFG per function, stable ids |

### 5.3 Language server

Replace text scanning with an AST/type index shared with `sema`. Capabilities:
diagnostics, hover, completion, definition, references, rename, document and
workspace symbols, code actions (machine-applicable fixes), formatting, inlay
hints. Negotiate capabilities; keep a compatibility table. Add a headless
`kode lsp --check` for CI.

### 5.4 Optional MCP

`kode mcp` is a separate subcommand (or a small companion binary) speaking MCP
over stdio. It wraps the JSON commands as tools: `check`, `build`, `test`,
`explain`, `project`, `doc`, `mir`. It has no AI dependency and no network
access; it is an adapter over the CLI, not a second compiler.

### 5.5 Agent end-to-end test

A fixture project and a script that uses only `kode project`, `kode check`,
`kode build`, `kode test`, `kode explain` and `kode lsp` to find, fix and verify a
bug. It runs in CI so an interface break fails a build, not an agent's day.

---

## 6. Performance and binary size

| Lever | Action | Gate |
|---|---|---|
| Ownership opt | Elide RC for unique values; stack/region allocation by escape analysis | same program output, fewer retains, measured time/RSS |
| Backend | LTO, PGO, `-O2`/`-O3`, `--gc-sections`, ICF; keep textual IR | size and time per release |
| Runtime | `no_std` + `alloc` for the core half; keep TLS/net in the net half | hello < 300 KB, server < 1 MB |
| Modularity | Keep the core/net archive split; add a feature report | `kode doctor` lists the half linked |
| Arithmetic | Checked `+ - *` via overflow intrinsics | ≤ 20% regression on arithmetic loops, or optimize |
| Compile time | Measure `kode check` per 5k lines; cache MIR per module | < 100 ms target |
| Debug | DWARF line tables and a backtrace decoder | useful stack on a caught error |

No optimization merges without before/after numbers in `benchmarks/report.md`
(rule 8). The binary-size gate stays per example, not one global number.

---

## 7. Test strategy

1. **Conformance** (exists): run-pass with leak checks, compile-fail codes, fmt,
   self-host parity. Every change runs it.
2. **Ownership corpus** (new): accept/reject programs for move, borrow, escape,
   shared/weak, one file per rule with an expected diagnostic or output.
3. **MIR verifier** (new): retain/release balance, ownership state, ABI consume vs
   borrow for every runtime symbol. A lowering bug fails before LLVM.
4. **Sanitizers** (new CI): ASan, TSan, UBSan on generated programs and the runtime
   C ABI; LSan alongside the leak checker.
5. **Fuzzing** (new CI): lexer/parser, diagnostics JSON, MIR verifier.
6. **Stress** (extend): 63/64/65 fields, cycles and weak graphs, 1,000 tasks,
   cancellation, channel close races.
7. **Performance and size** (exists, tighten): budgets enforced per release.
8. **Agent E2E** (new): §5.5.

---

## 8. Migration stages

Each stage is one branch, one ADR where semantics change, and one gate. No stage
starts before the previous gate is green.

### S0 — Hardening (no language change)

- Replace `i64` refmask assumptions with a descriptor (bit vector or bytes) and add
  a stable diagnostic for a field-count limit; remove the 65-field panic.
- Make the ABI marker cover every layout (class base, weak fields, list, map) and
  refuse a mismatch; bump on any change.
- Add the MIR ownership verifier and the runtime ABI contract table.
- Add ASan/TSan/LSan/UBSan and fuzzing to CI.
- Add the checked-arithmetic decision (recommended: checked by default).
- Fix the binary-size numbers in the docs.

**Gate:** 64 fields release every reference field; 65 fields is a stable error;
sanitizers and fuzz are clean; no behaviour change to a passing program.

### S1 — Ownership facts in MIR (internal)

- Replace the ad-hoc `owned`/`borrowed` flags with an explicit state
  (`Owned`, `Borrowed`, `Moved`, `Shared`, `Weak`).
- Verify balance and state in `kode_mir::verify`; keep surface semantics.
- Emit ownership facts from sema for locals, params, returns and closures.

**Gate:** identical output on the whole suite; the verifier finds a seeded bug.

### S2 — `Shared<T>` and `Weak<T>` are explicit

- Make RC a type, not a default; `class`/list/map map to `Shared` in the legacy
  edition.
- Migrate stdlib graphs to `Shared`/`Weak`; add `Mutex<T>` and cancellation.
- ABI bump; update the layout tag and `kode doctor`.

**Gate:** all programs behave the same under the legacy edition; cycle/weak
stress tests leak zero; the ABI mismatch is refused.

### S3 — Inferred borrows (internal, diagnostics only)

- Region inference for locals and non-escaping borrows; escape analysis for stack
  and region allocation.
- Emit *warnings*, not errors, for a move/borrow problem in the legacy edition.
- Ship `kode explain` text and the accept/reject corpus.

**Gate:** the corpus matches; no false positive on the existing suite; a
measurement shows RC elision.

### S4 — Edition `2027`: owned by default

- New edition enables moves, NLL borrow checks, inferred regions, `?`, structured
  concurrency, `Shared`/`Weak`, checked arithmetic.
- Legacy edition keeps today's semantics and warns on new-edition-only features.
- `kode migrate --edition 2027` rewrites the mechanical cases; `kode check` lists
  the rest.

**Gate:** the stdlib and `selfhost` build and pass under the new edition; the
legacy suite is unchanged; benchmarks and sizes are within budget.

### S5 — Strict ownership is the default

- New projects default to the 2027 edition; the legacy edition is maintained for
  one release line and then removed.
- Remove the implicit-RC default path once the ecosystem has moved.

**Gate:** a deprecation policy is published; the legacy line has a removal date.

### S6 — Self-host codegen and Stage 2

- Add a code generator to the port; Stage 1 builds Stage 2 byte for byte.
- Keep the Rust compiler as the oracle until Stage 2 is stable.

**Gate:** `./scripts/selfhost.sh stage2` is green; the Stage 2 binary passed the
conformance suite.

---

## 9. Production-readiness gates

A release is production-ready only when all of these hold:

| Gate | Requirement |
|---|---|
| P1 Safety | No safe-code UB; ASan/TSan/LSan/UBSan clean; fuzz clean; ownership corpus green; borrow checker has no known unsoundness |
| P2 Memory | Zero leaks in the suite; cycles documented as avoidable; destruction deterministic; no use-after-free in stress tests |
| P3 Diagnostics | Versioned JSON schema; every code documented; every error has a help line; no panic on malformed input; stable exit codes |
| P4 Tooling | Semantic LSP; `kode project`/`build`/`doc` JSON; agent E2E passes; optional `kode mcp` |
| P5 Performance | Benchmark budgets met and published; no regression without numbers |
| P6 Size | Size gate per example; runtime halves reported; no dependency added without a measured cost |
| P7 Compatibility | ABI marker covers every layout; editions and a deprecation policy; a migration tool |
| P8 Platform | Windows pack run natively and recorded; cross-compile documented |
| P9 Self-host | Front-end parity stays green; Stage 2 builds itself |

---

## 10. Risks and open questions

1. **Default semantics.** Approve unique-by-default with a legacy edition, or keep
   RC as the default and offer ownership only as an opt-in mode? Recommendation:
   unique-by-default in a new edition, legacy preserved for one line.
2. **Lifetime inference scope.** Accept the rule that an escaping borrow writes
   `borrow param` and everything else is inferred?
3. **Cycle policy.** `Weak` plus regions, no collector for v1 — confirmed?
4. **Checked arithmetic.** Checked by default in the new edition, wrapping
   operators opt-in — confirmed?
5. **ABI discipline.** Every layout change bumps the marker, even a byte, and old
   archives are refused — confirmed?
6. **MCP shape.** A `kode mcp` subcommand over the CLI, or a separate companion
   binary? Recommendation: subcommand, no AI dependency.
7. **Self-host sequencing.** Should S6 wait until S4/S5, or run in parallel on the
   current semantics?

---

## 11. What this document does not do

It does not change the memory manager, the language, the ABI or the runtime. It
does not schedule work or promise dates. It asks for a decision on the direction
and on each stage gate before any code moves.
