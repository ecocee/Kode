# ADR 0066: Reclaiming reference cycles

Status: **accepted and implemented (opt-in, default off)**. This record changes
no language or ABI behaviour. See section 5 for what the 0.3.15 slice does.
Date: 2026-12-22.
Related: ADR 0005 (reference counting), ADR 0038 (`weak` references),
`docs/architecture/memory-model.md`, `benchmarks/leaks/report.md`.

## 1. Context

Every heap value is reference counted (ADR 0005). Two objects that hold each
other through strong fields keep both counts above zero and are never freed.
The measured evidence is `benchmarks/leaks/report.md`: `cycle.kode` leaks 2
objects and `ring.kode`, a ring of 10,000, leaks 10,000.

`weak` fields (ADR 0038) make a back-edge non-owning, so a program can avoid
the cycle. They do not reclaim a cycle that strong fields already built. The
class header already carries `weakmask`, `weak_rc` and the `DROPPING` sentinel
(`crates/kode-rt/src/core/object.rs`), so any collector must work with those
states and with atomic reference counts.

Constraints for this decision:

- No language-breaking change. Existing programs keep their meaning.
- Off by default. A program that does not opt in pays no CPU and no RAM cost.
- Keep the class header and ABI 0006 unchanged unless an approved ADR says
  otherwise.
- Work with weak shells: an object that is destroyed but still referenced by a
  weak link must not be collected or reused.
- Correct with `spawn`/`await`: reference counts are atomic in every program.

## 2. Options

### (a) Opt-in cycle collector in `kode-rt` (trial deletion / Bacon-Rajan)

A tracing pass over a candidate set finds cycles that are unreachable from
anything outside the set. Trial deletion (Bacon-Rajan) fits reference counting
because the count itself is the root test: subtract every internal edge; an
object whose resulting count is zero is part of an unreachable cycle, and is
freed; the others are restored.

- **How it would be enabled:** a runtime flag (environment variable or a
  compile-time option), default off. No new syntax. No header change is
  required for the basic form: candidates can live in a side buffer and a side
  trial-count map, and the existing `rc` stays the owner count.
- **Write barrier:** when the collector is enabled, storing a strong field
  link pushes the target onto a candidate buffer. When disabled, the barrier
  is one conditional branch (or compiled out of the runtime path).
- **Collection point:** a stop-the-world collection at a safe point (for the
  first slice, one explicit runtime entry point or the existing
  `kode_rt_finish` path). Incremental or allocation-triggered collection is a
  later step, not part of the first slice.
- **Free path:** the collector uses the same `drop_obj`/weak-shell logic; a
  candidate found to be unreachable has its strong fields released, then
  enters the normal destruction path. Weak shells stay alive until the last
  weak link disappears.
- **Safety work:** respect `DROPPING` and `weak_rc`; never collect an object
  with a strong count from outside the candidate set; coordinate with atomic
  counts, or restrict the first slice to single-threaded programs and refuse to
  run when tasks exist. Fuzz with ASan/UBSan and run the leak-check suite.
- **Cost (collector enabled only):**
  - RAM: no per-object header bytes. A candidate buffer of 8-byte pointers
    (bounded by the number of objects touched since the last collection) plus
    a side table of trial counts; worst case O(live objects). No cost when off.
  - CPU: one side-table write per strong field store (roughly a hash update)
    and a stop-the-world pass O(candidate graph) per collection. No cost when
    off. Collection pauses grow with the candidate set; a program that builds
    no cycles still pays the barrier.
- **Risk:** the collector is a second ownership mechanism. A bug in the
  barrier or trial counts is memory corruption, so it must stay opt-in and
  behind leak-check and sanitizer tests until proven.

### (b) Stronger `weak` diagnostics only

Add compile-time warnings when a class has two fields that look like a cycle,
and a runtime leak report that names the objects still alive at exit.

- **Cost:** near zero at run time; a few checks in the compiler.
- **Safety:** no new free path, so no risk of premature free.
- **Limit:** a warning cannot prove a cycle (a field can point to `none`, a
  graph can cross classes, lists and maps); it also does not reclaim existing
  leaks. It helps users avoid the bug but does not remove the limit.

### (c) Ownership / borrow model

Add move/borrow annotations or a region/arena type and check them statically.

- **Best ceiling:** cycles become a compile error or a separate allocation
  model, not a runtime problem.
- **Cost:** every existing program and the whole MIR ownership verifier
  change; it is a language-breaking redesign, not a patch. The plan's own
  notes put a collector and arenas after v1.0 for this reason.
- **Verdict:** a long-term direction, not an answer for 0.3.x.

## 3. Decision

Adopt **(a)**: an opt-in cycle collector in `kode-rt`, using trial deletion
(Bacon-Rajan), disabled by default and with no language or ABI change.

Keep (b) as a cheap companion when `weak` diagnostics are improved, and keep
(c) as a future language design task. Do not make the collector the default
until it has passed leak-check, sanitizer and multi-threaded tests and its
RAM/CPU cost is measured on `benchmarks/leaks/` and `benchmarks/`.

## 4. Consequences

- A program that never enables the flag behaves exactly as today, including
  the `KODE_LEAK_CHECK=1` result for strong cycles.
- An enabled program can collect a strong cycle; with `KODE_LEAK_CHECK=1` its
  leak count must reach zero for the cycle cases that opt in. The first
  implementation slice, if it lands, must ship leak-check tests that fail
  without the flag and pass with it, plus a note on overhead.
- The collector needs a write barrier on strong field stores only while it is
  enabled. This is the main performance constraint and the main risk area.
- No version bump is implied by this ADR. No syntax changes.

## 5. Implementation note (0.3.15 slice)

The first slice is in `crates/kode-rt/src/core/object.rs`:

- **Flag:** `KODE_CYCLE_COLLECT=1` turns the collector on. It is read once in
  `kode_rt_init`; with the variable unset every code path is unchanged.
- **No per-store barrier.** Collection runs at a safe point (`kode_rt_finish`)
  and takes a snapshot of every live class instance from a registry that is
  kept only while the flag is on. Because the program is not running during
  the pass, a field store cannot race the snapshot or the trial counts. This
  avoids a barrier call on every store and keeps the off path at one relaxed
  flag load per class allocation/free. The cost is that the pass is
  stop-the-world at exit, not incremental during the program.
- **Trial deletion:** each snapshot object starts with `rc` minus the strong
  fields from other snapshot objects. References held by locals, lists, maps,
  channels or tasks are not subtracted, so they keep the object rooted.
  Objects that reach zero are reachable only from each other and are freed
  together. Cycles through a list or map are therefore left alone in this
  slice (conservative).
- **`DROPPING` and weak shells:** every cycle member is moved to `DROPPING`
  before its fields are touched, so a retain or weak upgrade cannot observe a
  half-freed object. Strong fields that leave the dead set are released
  normally; weak fields are dropped through `kode_weak_drop`. A shell that
  still has weak links is freed by the last weak drop, exactly like a normal
  destruction.
- **Threads:** the entry points that start a thread (`kode_task_spawn`,
  HTTP client and server, TLS server) set a `THREADS_STARTED` flag. Once set,
  the collector skips the pass, so a multi-threaded program keeps the old
  reference-counting result. That is safe but not complete: concurrent
  collection is future work.
- **Evidence:** `cargo test -p kode-cli --test memory_safety cycle_collector`
  checks that the two-object cycle and the 10,000-object ring leak without the
  flag (exit 3) and pass the leak check with it (exit 0), and that a weak
  back-edge tree is unchanged. `./benchmarks/cycle/run.sh` measures the
  always-on cost of the flag on a 200,000-object allocate/free loop.
