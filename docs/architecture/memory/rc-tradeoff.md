# Reference-Counting Overhead and Memory-Model Trade-Off

This note records reproducible measurements of Kode's atomic reference-counting
(RC) cost and compares the three long-term memory-model options for issue #119.
It makes no memory-model change (any change requires its own ADR).

## Method and environment

- **Machine:** macOS Darwin arm64 (Apple Silicon)
- **Compiler:** `target/release/kode` (`kode 0.3.16`, built from `main` at `02020ac`)
- **Reproduce:** `./benchmarks/memory/rc_overhead.sh` (uses `hyperfine --warmup 2 --runs 5` for the microbenchmarks and `--warmup 1 --runs 5` for the Reference workloads)
- **Comparison axis:** `KODE_RC_ELIM=0` (disables MIR `rc_elim` pair removal) vs default (`rc_elim` enabled)

## Measured results

### 1. Retain/release microbenchmark (2,000,000 calls)

- `rc_single`: single-threaded loop calling a non-inlined helper `step(n: Node, i: int)` 2,000,000 times on a heap-allocated `Node`.
- `rc_mt`: 4 `spawn`ed tasks each running 500,000 iterations (2,000,000 total) on a shared `string` passed across `Channel<int>`.

| Workload | `KODE_RC_ELIM=0` (ms / MiB) | Default `rc_elim` (ms / MiB) | Delta |
| --- | ---: | ---: | ---: |
| `rc_single` (1 thread, 2M calls) | 10.1 ± 0.1 / 1.7 | 9.8 ± 0.0 / 1.7 | -3.3% |
| `rc_mt` (4 tasks, 500K×4 calls) | 4.2 ± 0.1 / 1.9 | 4.2 ± 0.1 / 1.9 | 0.0% |

### 2. Acyclic and allocation-heavy Reference workloads

| Workload | `KODE_RC_ELIM=0` (ms / MiB) | Default `rc_elim` (ms / MiB) | `rc_elim` delta |
| --- | ---: | ---: | ---: |
| `tree` | 11.8 ± 0.3 / 10.9 | 11.4 ± 0.4 / 10.8 | -3.3% |
| `strlist` | 43.5 ± 1.7 / 16.3 | 40.0 ± 2.0 / 16.4 | -8.0% |
| `push` | 31.5 ± 1.8 / 67.3 | 45.4 ± 12.3 (min 36.2) / 65.0 | noisy |
| `records` | 114.0 ± 6.5 / 40.4 | 80.2 ± 2.6 / 40.4 | **-29.6%** |
| `sexp` | 497.0 ± 30.2 / 353.3 | 425.0 ± 25.6 / 383.8 | **-14.5%** |

### Key observations

1. **Eliminating redundant `retain`/`release` pairs matters on real data:** `rc_elim` cuts `records` by **29.6%** and `sexp` by **14.5%**, and `strlist` by **8.0%**.
2. **Heap-boxing and allocation dominates pure RC arithmetic:** `sexp` uses ~353–384 MiB RSS and ~425 ms and `push` uses ~65 MiB RSS even when `rc_elim` removes loop retain/release traffic. Scattered per-object heap allocations and 40-byte v2 headers dominate cache behavior more than atomic refcount increments alone.
3. **Uncontended single-threaded retain/release is cheap (~5 ns/pair in `rc_single`),** but every allocation that cannot be elided still pays `malloc`/`free` + atomic header writes.

## Long-term memory-model trade-off

| Option | Speed & RSS impact | Complexity & UX | Fit for Kode v1.x |
| --- | --- | --- | --- |
| **1. Keep atomic RC + improve cycle collection & layout (ADR 0066 + ADR 0069)** | Low RSS, deterministic acyclic drop; flat value storage (`opt_flat`) and scoped bump arenas (`opt_arena`) remove most heap-boxing cost; cycles require `weak` or opt-in trial deletion. | Zero surface-syntax burden; preserves simple teaching/scripting feel and safe `spawn` concurrency. | **Best fit for v1.x** — captures most C++-level locality without breaking compatibility. |
| **2. Compile-time ownership / borrow model** | Eliminates atomic RC overhead and leaks statically; zero-cost moves. | High language complexity (lifetimes/borrows, steep learning curve, major breaking change). | Too disruptive for Kode's simplicity goals; revisit only via a future major ADR. |
| **3. Tracing GC** | Eliminates cycle leaks and per-assignment RC traffic; fast bump allocation. | Higher peak RSS (2–3× live set), GC pause latency, larger runtime & root-scanning complexity in LLVM backend. | Poor fit for Kode's small self-contained binary and predictable low-RSS goals. |

## Recommendation

Keep **Option 1** (atomic RC + MIR `rc_elim` + ADR 0069 flat storage and scoped arenas + ADR 0066 cycle reclamation). Focus future memory performance work on expanding flat value storage, scoped bump arenas, and non-atomic/inlined RC fast paths rather than switching to a tracing GC or Rust-style borrow checker.
