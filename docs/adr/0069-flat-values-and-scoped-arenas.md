# 0069 — Flat value storage, scoped bump arenas, and loop vectorization

Status: proposed
Date: 2026-12-24.

## Context

On the Reference small-size benchmark suite (`Kode 0.3.16`, macOS arm64), Kode
keeps full reference-counted memory safety and checked arithmetic, but trails
`clang++ -O2` primarily due to memory layout and per-object allocation rather
than LLVM codegen alone:

| Workload | Kode `0.3.16` | C++ (`-O2`) | Main bottleneck |
| --- | ---: | ---: | --- |
| `push` | 36.3 ms / 72.9 MB | 6.3 ms / 17.4 MB | 1M heap-boxed `Item` objects with RC headers |
| `sexp` | 299.3 ms / 322.4 MB | 84.0 ms / 96.9 MB | scattered heap allocations and owned lists |
| `sum` | 7.1 ms / 9.5 MB (after PR #144) | 2.9–3.2 ms / 5.5–9.5 MB | 64-bit elements and scalar overflow check blocking SIMD |
| `blur` | 35.8 ms / 9.8 MB (after PR #144) | 23.8 ms / 4.4 MB | 64-bit elements and bounds/overflow checks |

Compute-only microbenchmarks (`fib`, `loop_mod`, `mandel`) are already within
1.08–1.18× of `clang++ -O2` after PRs `#141`–`#143`. On `collatz`, Kode
(210.7 ms) already beats checked-overflow C++ variants (216.0–258.0 ms); only
unchecked C++ (144.0 ms) is faster.

The remaining gap across real data-structure workloads comes from three
structural causes:

1. **Every class instance is individually heap-allocated and RC-tracked.**
   A list `[Item]` stores pointers to scattered heap objects, inflating RSS
   (4.2× on `push`) and causing cache misses and per-object `malloc`/`free`.
2. **Short-lived, non-escaping allocations hit the general heap allocator.**
   Temporary objects and scratch collections pay full `malloc`, RC header, and
   `free` overhead even when their lifetime ends with a single scope or function.
3. **Inner reduction loops cannot auto-vectorize.**
   Checked `adds`/`b.vs` traps inside tight `for` loops (such as `total += x ^ p`
   in `sum`) stop LLVM from emitting NEON/SSE vector instructions.

## Decision

Keep Kode's reference-counted memory model, safe unbounded heap, and
tasks/channels concurrency intact. Add data-layout and allocation optimizations
incrementally in three phases, each gated by its own conformance tests and
`hyperfine` measurements:

### Phase 1 — Flat / inline value storage for plain structs

- Allow small, cycle-free, scalar-only class types (no reference fields, no
  inheritance/virtual dispatch, not stored in shared/captured/weak references)
  to be stored **inline** inside homogeneous lists (`[Item]` laid out
  contiguously as `[rc][kind][len][cap][data]` where `data` holds packed fields
  directly instead of object pointers).
- Preserve existing semantics at the language surface (no new syntax required
  for the compiler-chosen flat layout); fall back to heap-boxed RC layout when
  a reference escapes, is aliased across tasks/channels, or is stored in a
  `weak` reference.
- Follow the existing `kode-target` offset discipline (ADR 0046) and add no
  cross-crate ABI drift.

### Phase 2 — Scoped bump arenas for non-escaping allocations

- Introduce an internal, opt-in bump-pointer arena in `kode-rt` backed by
  growable slab chunks (not a fixed-size reservation that crashes on overflow).
- In MIR, when escape analysis proves a group of objects or scratch lists does
  not outlive a function or loop scope and does not cross a task/channel
  boundary, allocate them from the scoped arena with pointer-bump allocation and
  reclaim the entire chunk in O(1) at scope exit.
- Keep `KODE_LEAK_CHECK=1` strict: arenas must track allocated bytes and free
  all chunks before process exit.

### Phase 3 — Loop overflow elision and vectorization

- Extend `elide_loop_overflow` in `crates/kode-mir/src/opt.rs` to handle
  nested counted loops and simple reductions (such as `total += x ^ p` over
  bounded element ranges when provably safe), emitting `AddNsw` / `SubNsw` /
  `MulNsw` so LLVM can auto-vectorize with NEON/SSE.
- When overflow cannot be statically disproved, keep exact runtime trapping
  semantics (no silent UB).

## Alternatives considered

1. **Replace RC with a no-heap data-stack memory model.**
   Moving all containers to compiler-managed virtual-memory bump stacks can
   eliminate the general allocator entirely, but requires a breaking redesign of
   Kode's memory model, complicates concurrent tasks and channels, and introduces
   hard crashes when a container exceeds its pre-reserved address space. Rejected
   in favor of keeping RC and adopting flat storage + growable scoped arenas.
2. **Disable overflow checks and bounds checks globally.**
   Would improve microbenchmarks like `collatz` and `sum` immediately, but
   gives up Kode's memory and integer safety guarantees by default. Rejected.
3. **Do nothing beyond local peephole optimizations.**
   Peepholes have already brought `loop_mod`/`fib`/`mandel` close to C++, but
   cannot eliminate the 4.2× RSS and pointer-chasing cost of heap-boxed `[Item]`
   lists in workloads like `push` and `sexp`.

## Consequences

- **Positive:**
  - Keeps full backward compatibility, RC safety, tasks, and channels.
  - Attacks the largest measured gaps (`push`, `sexp`, `records`, `scene`, `sum`)
    directly through memory layout and allocation locality.
  - Every phase can be shipped, measured, and reverted independently.
- **Negative / Risks:**
  - Adds a second representation for lists of eligible plain structs, increasing
    complexity in `kode-mir` and `kode-llvm` (must reuse shared helpers and keep
    MIR ownership verifier checks from ADR 0051 green).
  - Escape analysis must be conservative to avoid dangling arena pointers; any
    doubt falls back to standard RC heap allocation.
  - Each phase requires an updated `benchmarks/report.md` entry before merging
    (`AGENTS.md` rule 8).
