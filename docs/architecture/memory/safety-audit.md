# Kode Memory-Management and Memory-Safety Audit

**Audit date:** 9 December 2026

**Scope:** read-only source review and reproduction of existing and boundary tests. No source files or repository test fixtures were changed.

> **Update (2026-12-16):** this audit is a dated snapshot. Since 9 December,
> `weak` references are implemented under ABI 0006 (ADR 0038), the compiler has
> cargo-fuzz targets, and CI has an ASan/UBSan/TSan matrix. See [STATUS.md](../../STATUS.md)
> and [sanitizers.md](sanitizers.md) for the current state.
>
> **Update (2026-12-17):** a scalar-only `extern fn` boundary now exists
> (ADR 0062, `crates/kode-cli/tests/ffi.rs`). It accepts `int`, `float`, `bool`
> and unit only; strings, pointers, buffers, callbacks and returned ownership
> remain rejected with E0427. Finding M6 and section 8 below describe the state
> before that change.

## Executive summary

Kode has a substantial, explicit reference-counting implementation across semantic lowering, MIR, LLVM IR and the Rust runtime. For acyclic object graphs and the tested language features, the implementation is internally consistent and has strong leak-check coverage.

The audit confirms the following significant gaps:

1. **Strong-reference cycles leak.** This is confirmed by the repository's dedicated benchmark and reproduced locally.
2. **Object and enum refmasks have a hard field boundary at 63 fields.** A 64th reference field leaks when it contains a dynamically allocated string; 65 or more reference fields can abort MIR lowering with a shift-overflow panic.
3. **The current model has no Rust-style alias, move, borrow or lifetime analysis.** It relies on MIR ownership conventions rather than compile-time proof.
4. **The runtime's retain/release protocol needs closer concurrency proof.** The atomic implementation avoids ordinary count races, but the current retain implementation has a load/fetch-add race window; no corresponding language escape path or sanitizer reproduction was found, so this remains a hypothesis rather than a confirmed vulnerability.
5. **No AddressSanitizer or ThreadSanitizer gate exists in the repository.** Existing leak checks prove allocation balance only at process exit and are not a substitute for memory or race sanitizers.

## 1. Ownership model traced end to end

### 1.1 Source and semantic ownership information

The semantic checker records expression types and creates `Checked` data consumed by MIR lowering:

- `crates/kode-sema/src/types.rs`
- `crates/kode-sema/src/check/mod.rs:107`
- `crates/kode-sema/src/check/mod.rs:567`

The semantic model is typed, but it has no ownership or borrowing metadata. Heap types are represented generically by MIR `Ty::Ref`.

### 1.2 MIR ownership rules

The ownership rules are defined in `crates/kode-mir/src/lower/mod.rs:1-13`:

- A value is owned or borrowed.
- Assignment, storage, collection insertion and return take ownership.
- Parameters are borrowed by callees.
- Function variables are released at normal and error exits.
- Temporaries are tracked for error cleanup.

The implementation of those rules is concentrated in:

- `Lowerer::own` — `crates/kode-mir/src/lower/mod.rs:798`
- `Lowerer::release_if_owned` — `crates/kode-mir/src/lower/mod.rs:808`
- `Lowerer::goto_error` — `crates/kode-mir/src/lower/mod.rs:837`
- `Lowerer::finish` — `crates/kode-mir/src/lower/mod.rs:907`

A borrowed value is usually retained when stored or returned. An owned value is released when no longer needed. Parameters are not retained by callees.

### 1.3 MIR verification

`crates/kode-mir/src/verify.rs` now validates structural MIR correctness plus
ownership state and the runtime ABI contract:

- Local indexes exist.
- Blocks and terminators exist.
- Calls reference valid functions and signatures.
- Operand types and targets exist.
- `Retain`/`Release` operands are reference values; scalars are rejected.
- Double release and use-after-release are rejected, including across blocks
  via a worklist dataflow analysis (`Live` / `Released` / `Indeterminate`).
- Retaining a released or indeterminate local is rejected.
- Runtime call arity and result presence match `RtFn::arity` / `RtFn::returns`
  and the `StdSig` table.
- Unreachable blocks are checked with a conservative all-`Live` entry.

It still does **not** verify:

- Full `retain`/`release` balance at function exit (relies on lowering's exit
  block); double release and use-after-release are caught per path.
- Whether a runtime ABI consumes or borrows an argument.
- Refmask width or field-index coverage.
- Whether temporary cleanup and normal cleanup are mutually exclusive.
- Interprocedural ownership or use-after-move.

### 1.4 LLVM lowering

`crates/kode-llvm/src/lower.rs` emits MIR `Retain` and `Release` operations to runtime calls.

The runtime ABI declarations include:

- `kode_retain`
- `kode_release`
- `kode_rt_init`
- `kode_rt_finish`

LLVM lowering does not itself own or reclaim memory. It is responsible for translating the MIR instruction sequence correctly into calls.

### 1.5 Rust runtime lifecycle

Every heap value shares the header:

```text
[rc: i64][kind: i64]
```

The runtime implementation is in `crates/kode-rt/src/object.rs`.

- `alloc_object` creates a count of 1.
- `kode_retain` increments it.
- `kode_release` decrements it and dispatches destruction at zero.
- `drop_obj` releases strong fields according to `refmask`.
- `drop_list` releases list elements when the list owns references.
- `drop_map` releases keys and referenced values.
- `drop_buffer` frees copied byte storage.
- `drop_task` joins and releases a task result if it was not awaited.
- `drop_chan` releases queued reference payloads.

## 2. Verified findings

### Finding M1 — Strong object cycles leak

**Severity:** High

**Status:** Confirmed

**Evidence:**

- `benchmarks/leaks/cycle.kode`
- `benchmarks/leaks/ring.kode`
- `benchmarks/leaks/report.md`
- `crates/kode-rt/src/object.rs:142-178`

A strong cycle keeps every object's count above zero. `kode_release` cannot enter the destruction path, and no cycle collector exists.

Local reproduction:

```text
nocycle.kode: exit 0, leaked 0
cycle.kode:   exit 3, leaked 2
ring.kode:    exit 3, leaked 10000
```

The dedicated script passed and reproduced the recorded table:

```text
./benchmarks/leaks/run.sh
```

**Impact:**

- Parent/child graphs, observers and ring structures retain memory indefinitely.
- The leak becomes visible only with `KODE_LEAK_CHECK=1` at process termination.
- Normal production binaries silently retain the graph.

**Mitigation available today:** manually clear one strong back-edge. This convention is unenforced and not scalable.

### Finding M2 — 64th object field can leak

**Severity:** High

**Status:** Confirmed

**Evidence:**

- `crates/kode-mir/src/lower/data.rs:906-915` builds an `i64` refmask.
- `crates/kode-rt/src/object.rs:244-256` only walks fields `0..nfields.min(63)`.
- `crates/kode-rt/src/object.rs:188-213` accepts arbitrary `nfields`.
- No class-field count limit was found in `kode-sema`.

A temporary 64-field class was built with a dynamic string in field 63. Running it with `KODE_LEAK_CHECK=1` produced:

```text
exit=3
dynamic63
kode: memory leak: 1 object(s) were never freed
```

The first 63 fields were released, but the 64th field was not covered by the runtime destruction mask loop.

The same limit affects enum payload objects and closures that use the class-object representation because they share `refmask` handling.

### Finding M3 — 65 or more reference fields abort MIR lowering

**Severity:** High

**Status:** Confirmed

**Evidence:**

- `crates/kode-mir/src/lower/data.rs:912` uses `1 << field_index`.
- The same pattern is used for enum payload masks in `data.rs:966`.
- There is no class-field count limit in semantic analysis.

A temporary 65-field class reproduced:

```text
thread 'kode' panicked at crates/kode-mir/src/lower/data.rs:912:38:
attempt to shift left with overflow
```

**Impact:** compiler abort with exit 101, instead of a stable diagnostic. This is a confirmed compiler robustness defect, and not a runtime memory vulnerability by itself.

### Finding M4 — Cycle collector is absent, but `weak` design is mature

**Severity:** Medium architectural risk

**Status:** Confirmed design gap

`docs/adr/0038-weak-references.md` contains a detailed proposed weak-field layout and upgrade protocol, but the implementation is absent.

The runtime currently provides no weak counts or shell-preserving destruction. The repository explicitly states this in:

- `docs/architecture/memory-model.md:35-48`
- `docs/reference/spec/07-planned.md:17-19`

### Finding M5 — Atomic refcount race needs a formal concurrency proof

**Severity:** Medium to high, unconfirmed

**Status:** Hypothesis, not a confirmed defect

`crates/kode-rt/src/object.rs:118-138` implements retain with:

```text
load rc
if rc <= 0: return
fetch_add(1)
```

This is separate from `kode_release`, which uses `fetch_sub(..., Ordering::Release)`.

A concurrent release can in principle reach zero and free the object after a retain's load but before its `fetch_add`. The subsequent increment would dereference or modify freed memory.

Why this is not reported as confirmed:

- No source-level language escape path was found that allows an arbitrary heap pointer to be borrowed concurrently while only the other thread still owns it.
- Kode tasks and channels appear to use ownership transfer, as documented in `docs/adr/0026-channel-typing.md` and implemented in MIR.
- The repository has no ASan/TSan reproduction that demonstrates the race.
- The runtime unit test suite contains balanced concurrent retain/release tests but not a one-owner/borrow race test.

Existing concurrency tests:

- `crates/kode-rt/src/object.rs:301` — concurrent balanced pairs.
- `crates/kode-rt/src/object.rs:330` — multiple simultaneous last releases.
- `crates/kode-rt/src/object.rs:356` — object created after threads exist.
- `crates/kode-rt/src/channel.rs`
- `crates/kode-rt/src/task.rs`
- `crates/kode-llvm/tests/errors_concurrency.rs`

A positive test should prove a borrow cannot race with destruction before this protocol is declared safe.

### Finding M6 — No user-facing C FFI ownership boundary exists

**Severity:** Medium architectural limitation

**Status:** Confirmed

`extern fn` is not implemented in the audited revision. The repository's external ownership boundary is the runtime's `extern "C"` ABI, not a Kode-to-C FFI surface. (A scalar-only boundary was added later; see the update note at the top and ADR 0062.)

Consequences:

- External pointers cannot currently enter the language with ownership annotations.
- Unsafe pointer conversion is isolated to Rust runtime functions.
- Adding C FFI would introduce raw pointers, borrowed pointers, returned ownership and destroy callbacks that the current semantic model cannot express.

### Finding M7 — MIR RC elimination is conservative, but is not ownership-verification

**Severity:** Medium risk

**Status:** Not a confirmed defect

`crates/kode-mir/src/opt.rs:102-117` removes a retain/release pair only inside one block when it proves that no assignment, store, consuming runtime call or second retain occurs.

Unit tests cover:

- Borrowed argument pairs.
- Null releases.
- Reassignment.
- Storing a value.
- Second retains.

No failing ownership-elimination case was found in the reviewed tests or reproduction suite.

## 3. Closures

Closures reuse class-object representation:

- Closure layout: `crates/kode-mir/src/lower/expr.rs:147-202`
- Closure lowering: `crates/kode-mir/src/lower/mod.rs:130-158`
- Reuse of `drop_obj`: `docs/adr/0028-function-values-and-closures.md:43-49`

Captures are allocated in the closure object, retained according to `Ty::Ref`, and released with `drop_obj`.

Verified characteristics:

- Closure captures are by value.
- Captures are retained when the closure is created.
- Captures are released when the closure object reaches zero.
- Named function values use the same object shape with no captures.
- Nested closures capture ordinary locals.

Potential leaks or cycles remain possible if a closure captures a variable that forms a graph cycle. This is the same general strong-cycle limitation, not a closure-specific bug found by the audit.

## 4. Collections

### Lists

List ownership is implemented in `crates/kode-rt/src/list.rs`:

- Push takes ownership or retains for the list according to lowering.
- Set releases the old item.
- Remove releases the removed item.
- Pop removes an item and transfers it to the caller.
- Clear releases every heap item.
- Slice retains items copied into the new list.
- Reverse does not change ownership.
- Packed lists use scalar or byte storage and release no heap pointers.

No list transfer bug was found in the reviewed alias test. A temporary list assignment returned the same object through a function and passed with no leak.

### Maps

Map ownership is implemented in `crates/kode-rt/src/map.rs`:

- Setting a key retains the key once.
- Setting a value takes ownership according to MIR.
- Replacing a value releases the old value.
- Removing a key releases the key and value.
- Keys and values are retained when copied into key/value lists.
- Map destruction releases every key and reference value.

No map-specific leak was found in the unit and conformance tests.

## 5. Error paths and early returns

The MIR has explicit error handling:

- Live temporaries are recorded in `pending`.
- `push_handler` snapshots the temporary depth.
- `goto_error` releases temporaries created since the handler.
- Normal function exit releases all heap locals.
- Error propagation releases locals and returns a default value.
- `finally` lowering runs cleanup before normal, break, continue, return and error paths.

Relevant code:

- `crates/kode-mir/src/lower/mod.rs:797-863`
- `crates/kode-mir/src/lower/mod.rs:907-944`
- `crates/kode-mir/src/lower/stmt.rs:160-280`
- `crates/kode-rt/src/error.rs`

Existing coverage includes:

- Early-return object tests.
- Nested error tests.
- Two throws replacing one pending error.
- Error isolation between threads.
- Error/concurrency conformance programs under `KODE_LEAK_CHECK=1`.

No confirmed error-path leak was found.

## 6. Tasks

Task ownership is implemented in `crates/kode-rt/src/task.rs`.

- Spawn packs arguments into a heap object.
- MIR transfers ownership of the block to the task.
- The worker releases the block after the thunk executes.
- Await transfers an owned result to the caller.
- A never-awaited task joins and releases its result on task destruction.

Awaited heap results are marked by MIR with `result_is_ref` and returned as owned values.

Existing task tests and leak-checked end-to-end programs cover normal and returned heap values.

No double-free or task/block leak was reproduced.

## 7. Channels

Channel ownership is implemented in `crates/kode-rt/src/channel.rs`.

The protocol is explicit:

- `send` transfers one reference for heap payloads.
- MIR retains borrowed payloads before transfer, then runtime `chan_send` does not retain again.
- `recv` transfers the queued reference to the caller.
- Close keeps queued values receiveable.
- Channel destruction releases all queued reference payloads.

The implementation is intentionally resistant to the historical double-retain leak described in `docs/adr/0026-channel-typing.md`.

No channel leak was found in leak-checked concurrency tests.

## 8. Runtime and FFI boundaries

The runtime uses `extern "C"` for the compiler/MIR ABI. This boundary assumes:

- Pointers are valid.
- Pointer ownership matches MIR instructions.
- `refmask` matches runtime object layout.
- Runtime and compiler share a stable ABI/layout version.

The code has layout-tag and ABI checks:

- `crates/kode-rt/src/lib.rs:53-57`
- `kode-layout` checks in `kode-target`
- Runtime ABI markers such as `kode_rt_abi_0006`

No language C FFI existed at the time of the audit, so foreign library pointer ownership was not a source of Kode memory bugs. ADR 0062 now adds a scalar-only `extern fn` boundary: it accepts no pointers, strings or callbacks, so foreign allocation ownership is still out of scope, but the boundary is explicitly unsafe and a mistaken C signature can still corrupt memory.

## 9. Existing verification coverage

Commands run during this audit:

```text
./benchmarks/leaks/run.sh
```

Result:

```text
nocycle: 0 leaked, exit 0
cycle: 2 leaked, exit 3
ring: 10000 leaked, exit 3
```

```text
KODE_LEAK_CHECK=1 cargo test -p kode-rt -p kode-mir
```

Result:

```text
kode-mir: 6 passed
kode-rt: 64 passed
```

```text
KODE_LEAK_CHECK=1 cargo test -p kode-cli --test llvm_conformance
```

Result:

```text
11 passed
```

The suite provides extensive leak and behavior checks but no:

- ASan run.
- TSan run.
- Valgrind run.
- Fuzzing of MIR ownership sequences.
- Formal retain/release balance verification.

## 10. Rust-inspired ownership and borrowing feasibility

An ownership/borrow model is feasible, but it should be a staged language feature rather than an immediate replacement of reference counting.

A full Rust-style model is incompatible with the current language design without significant restrictions:

- Kode has broad aliases, including class fields and collections.
- `a = b` is value assignment that currently keeps both references alive.
- Closures capture variables by value.
- Tasks and channels depend on transfer semantics.
- Collections store and return heap aliases.
- Generic and interface code must retain values at boundaries.
- No C FFI currently constrains raw pointer ownership, but adding it later will add more complexity.

Rust-style moves should be introduced only for cases that can be represented clearly:

- Explicit move/borrow syntax or annotations.
- Borrow validity tied to lexical scopes.
- Collection mutation through borrowed views.
- Closure captures with copy or borrow choice.
- Task/channel transfer and result ownership.
- Weak/optional references.

## 11. Three approaches

### Approach A — Improve reference counting

**Recommendation:** do this first.

Benefits:

- Smallest compatibility impact.
- Preserves language behavior.
- Builds on MIR already inserting retains/releases.
- Lowers the chance of regressions.

Required work:

- Add `weak` reference support.
- Expand refmasks beyond 63 fields.
- Add MIR retain/release verification.
- Add a runtime ownership-contract table for every runtime symbol.
- Add sanitizer and stress tests.
- Add atomic compare-and-swap retain protocol and concurrency tests.
- Add allocation-source and line diagnostics for leaks.
- Add cycle regression tests.

Compatibility risk: low to medium. Syntax additions must be optional and staged.

### Approach B — Full ownership and borrowing checks

Benefits:

- Eliminates some use-after-free and double-move classes at compile time.
- Reduces retain/release operations.
- Gives stronger safety guarantees.

Costs:

- Requires major changes to existing alias semantics.
- May force moves, borrows and lifetime annotations into ordinary code.
- Closures, interface dispatch and collections become much more complex.
- Generic monomorphization must carry ownership facts.
- Public syntax and diagnostics break compatibility.

Compatibility risk: high.

### Approach C — Hybrid model

**Recommendation:** choose this for long-term evolution.

Keep automatic RC as the default. Add explicit ownership categories in selected areas:

- Move values for channels and task blocks.
- Borrowed parameters for functions.
- Owned returns for factories.
- Weak back-links for class graphs.
- Optional borrowing scopes for collections and closures.
- An unsafe or explicit boundary for future C FFI.

The existing model already has an implicit owned/borrowed split. A hybrid model would make that split explicit and machine-checkable without banning aliases.

Compatibility risk: medium if ownership categories remain inferred and opt-in.

## 12. Necessary implementation changes

### Type checker and semantic analysis

- Add ownership facts to types: `Owned`, `SharedBorrow`, `ExclusiveBorrow`, `Moved`.
- Track move state of heap locals.
- Reject use-after-move in non-RC fallback phases.
- Add field weakness and weak type modifiers.
- Define transfer rules for collection and map APIs.
- Define closure capture mode.
- Define task/channel transfer rules.
- Reserve diagnostics for ownership errors.

### MIR

- Replace ad hoc `owned`/`borrowed` flags with an explicit ownership state.
- Add MIR values representing moved, borrowed and weak references.
- Add ownership verification as part of `kode_mir::verify`.
- Emit weak-retain/weak-upgrade/destroy operations.
- Represent refmasks without fixed 64-bit limits.
- Add retain/release balance diagnostics for internal lowering errors.
- Preserve ownership facts through closures and monomorphized generics.

### Runtime

- Replace fixed 64-bit object masks with a bounded, allocation-safe descriptor or separate weak metadata.
- Implement weak count and shell lifetime for class instances.
- Use atomic compare-and-swap for retain-upgrade against destruction.
- Add explicit consume/borrow contracts to runtime functions.
- Add allocation origin and stack/type diagnostics under a debug flag.
- Add no-cycle and cycle-destroy tests.
- Add concurrency and sanitizer test targets.

### Diagnostics

Stable codes should cover:

- Use after move.
- Move outside its allowed scope.
- Borrow conflict.
- Lifetime escape.
- Weak target used after destruction.
- Invalid C-FFI ownership contract.
- Compiler MIR ownership verification failure.

All new codes need rows in `docs/reference/errors/index.md`, `kode explain` support and JSON diagnostics.

## 13. Prioritized engineering plan

### P0 — Prevent compiler and runtime corruption

1. Replace refmask `i64` assumptions with a field descriptor or 64-plus-bit representation.
2. Add a semantic limit and stable diagnostic until >64 fields are supported.
3. Remove the panic from large classes and enum payload lowering.
4. Add MIR tests for 63, 64 and 65 fields.

Exit condition: 65 fields produce a stable diagnostic, and 64 fields release all heap fields with zero leaks.

### P1 — Make retained object graphs safer

1. Implement weak references as defined in ADR 0038.
2. Add atomic weak upgrade using compare-and-swap or equivalent.
3. Add cycle/weak end-to-end tests.
4. Keep strong cycles as explicit non-leak-free graph behavior until a tracing collector is introduced.

Exit condition: weak parent back-links leak-check clean for self and mutual cases.

### P1 — Add ownership verification

1. Add MIR ownership balance verification.
2. Add a runtime ABI contract table with ownership for every external call.
3. Add an internal invariant test that fails on retain/release imbalance.
4. Instrument debug builds to detect invalid or negative refcounts.

Exit condition: lowering bugs are rejected before LLVM emission.

### P1 — Concurrency proof

1. Replace the retain load/fetch-add sequence with a race-safe upgrade protocol.
2. Add retain-vs-last-release tests.
3. Add channel/task alias stress tests.
4. Add ASan and TSan builds to CI.

Exit condition: sanitizer runs stay clean across channel/task stress tests.

### P2 — Leak diagnostics

1. Track allocation site under a diagnostic build mode.
2. Report object kind and source line for leaks.
3. Preserve the existing exit 3 behavior for leak checks.
4. Separate leak checking from cycle collection in documentation.

Exit condition: a leak identifies where the live object was allocated.

### P3 — Hybrid ownership

1. Expose transfer semantics for tasks/channels.
2. Make closure capture ownership explicit internally.
3. Add optional owned/borrowed diagnostics for collections and function calls.
4. Introduce borrowing syntax only after weak/cycle and MIR verification are stable.

Exit condition: common aliases remain source-compatible while new ownership annotations remove selected RC operations.

## 14. Compatibility risks

- Adding weak references changes object layouts and requires ABI bumping and runtime compatibility checks.
- Expanding refmasks changes object layout and may break old runtime archives.
- Full move/borrow checking would be source-breaking and likely require opt-in mode.
- Atomic protocol changes affect every heap object and can add synchronization cost.
- Runtime allocation-source tracking may alter binary size and performance.
- Closure capture rules may need syntax changes for borrow-by-reference semantics.
- C FFI would require ABI ownership declarations and unsafe escape hatches.

## 15. Final assessment

Kode's reference-counting implementation is not just documentation: MIR lowering and runtime drops demonstrate a concrete ownership system with tested acyclic behavior.

The repository is strongest in:

- Explicit MIR retain/release lowering.
- Collection and object destruction rules.
- Error and temporary cleanup.
- Channel transfer semantics.
- Task result ownership.
- Leak-check end-to-end coverage.

The repository is weakest in:

- Cyclic object graphs.
- Large object refmask coverage.
- Formal MIR ownership verification.
- Concurrency and sanitizer proof.
- A Rust-style type-system ownership model.

The shortest safe path is a **hybrid, staged approach**: improve and verify the existing RC runtime first, implement weak references and larger refmasks, formalize MIR ownership contracts, and only then add opt-in move/borrow language features.

### 1.5 Sanitizer support (PR-04)

Generated programs can be built with sanitizers by setting `KODE_SANITIZE` to a
comma-separated list of `address`, `undefined`, or `thread`. The compiler passes
`-fsanitize=...` to clang for both compile and link steps (`crates/kode-llvm/src/clang.rs`,
`crates/kode-link/src/link.rs`). The runtime is built normally: ASan still tracks its
allocations by interposing the allocator, but code inside the runtime archive is
not instrumented by UBSan or TSan.

Run: `./scripts/sanitize.sh [address|undefined|thread]`

Verified on macOS arm64 (2026-12-16): ASan, UBSan and TSan conformance suites
pass. CI runs a Linux x86-64 matrix with all three sanitizers. Fuzz targets for
the lexer, parser, checker and MIR lowering/verifier live in `fuzz/`.

Limitations: LSan is folded into ASan on Linux; TSan and ASan cannot be combined.
The Rust runtime itself is not instrumented, so defects inside runtime code are
not fully caught by generated-program sanitizers; runtime logic is covered by
Rust unit tests, leak checks (`KODE_LEAK_CHECK=1`) and fuzz targets.
