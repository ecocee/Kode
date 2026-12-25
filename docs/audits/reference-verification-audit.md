# Reference verification and benchmark audit

**Date:** 2026-12-23
**Target:** `the reference repository (URL omitted)`, `master` fetched on this date, commit `6a4acbf24437950c4b6351f7839840149f2415c6`
**Kode baseline:** branch `perf/bench-rust-cpp`, base `origin/main` `4f26095` (Kode 0.3.16)
**Scope:** Reference compiler, tests, benchmarks and CI, compared with Kode, with an
isolated parity test and benchmark plan. This report was written before adding any
new Kode implementation or test files.

The Reference source was inspected directly from GitHub. No other local repository
or clone was read, modified or copied. The numbers in this report are either from
Reference's published files or from commands run on this machine; they are not
estimates.

## 1. What Reference actually is

Reference is not Go. It is Wouter van Oortmerssen's statically typed systems language
written in C++ (about 30 headers and a CLI in `src/`, plus `stdlib/`). Its
compiler:

1. lexes, parses and resolves names;
2. type-checks a language with fixed-width integers, `f32`/`f64`, variable-size
   enums, relative references, slices, pools, coroutines, `simd for`, `par for`
   and an experimental linear-handle mode;
3. runs optimizer passes (`src/optimize.h`, `optimize_basecase.h`,
   `optimize_loops.h`, `optimize_reassoc.h`, `optimize_tre.h`, `bce.h`);
4. emits C, then either a native C compiler builds it or TinyCC JITs it in the
   compiler process (`--jit`);
5. links a runtime written in C (`src/runtime/`) that manages data stacks,
   workers, queues and runtime checks.

Memory is not reference counted or garbage collected. Values live on
compiler-assigned data stacks. Local data is freed by resetting a stack pointer,
construction happens in the destination, growth is a pointer bump, and
references are relative offsets that remain valid across growth. `slot_pool<T>`
and `slice_pool<T>` cover out-of-scope free/reuse. The compiler has static root
and lifetime rules, aliasing is allowed, and bounds-check elimination is
annotated with `checkfree` and tested with `--bce-test`.

The performance techniques Reference tests are: no allocator/destructor cost,
compact packed layouts, variable-size enums, narrow relative links, exact-size
growth, construct-in-place, tag dispatch instead of vtables, O(1) teardown,
checkfree kernels, and flat thread queues. The design notes also name the likely
losses: packed unaligned values, no aliasing information, copies, bounds checks
that survive, and awkward long-lived mutable shapes.

## 2. Reference test architecture

Reference has 5,984 tracked files, including a large fixture corpus. The categories
under `test/` and their fixture counts in the fetched tree are:

| Area | Files | Purpose |
| --- | ---: | --- |
| `codegen/` | 259 | C names, evaluation order, layouts, frames, aliasing, runtime behavior |
| `errors_tc/` | 2,462 | Expected type-checker rejections, recovery and markers |
| `errors/` | 120 | Expected parser/resolver rejections |
| `lifetimes/` | 150 | roots, byte views, borrowed contents, shrinking while live |
| `typing/` | 135 | types, generics, constants, narrowing, recursive returns |
| `optimizer/` | 110 | inlining, tail recursion, BCE, loop restatement |
| `stdlib/` | 92 | standard-library modules |
| `storage/` | 78 | relative references, pools, serialization |
| `runtime/` | 75 | diagnostics, slot/slice pool checks, array size checks |
| `threads/` | 50 | workers, queues, shared globals, lifecycle C tests |
| `lsp/` | 43 | protocol-driven language-server fixtures |
| `syntax/` | 41 | lexer, parser, dump grouping, imports |
| `coroutines/` | 28 | `coro fn` frames, results, failures |
| `reference_in_reference/` | 15 | three-stage self-compiled fixed point |
| `packages/` | 27 | path, C sidecar, CMake and package tests |
| `gfx/`, `ui/`, `physics/`, `audio/` | 38, 14, 9, 3 | native graphics/UI/physics/audio layers |

The Python runner (`test/run_tests.py`) drives the compiler and generated C. It
checks:

- parse, dump/reparse stability and typechecking with `--roundtrip --check`;
- generated C built and run at `-O0` and `-O2`, plus a third TinyCC JIT path;
- debug runtime checks with `GS_DEBUG=1`;
- `REFERENCE_THREADS=1` output equality for `par for` fixtures;
- BCE expectations (`// bce:elide`, `// bce:keep`) with `-O1 --check --bce-test`;
- second C-front end and SIMD-version builds (`GS_SIMD=0/1/2`, `GS_VEC=0/1`);
- native C tests for thread and memory-trimming lifecycles;
- three-generation Reference-in-Reference bootstrap, C fixed point, JIT/native
  self-compilation and self-checks;
- language-server protocol fixtures and VS Code extension tests;
- samples, formatter checks, runtime-header drift and documentation examples.

CI (`.github/workflows/ci.yml`) runs the baseline suite on Ubuntu, macOS and
Windows with MSVC/clang-cl or gcc/clang, a Linux ASan+UBSan instrumented compiler
and generated-C profile, a tree-sitter grammar check, and the self-hosted
compiler chain. There is no dedicated long-running fuzz workflow in
`.github/workflows`; fuzzing is scripted separately:

- `test/spmd_fuzz.py` generates valid random `simd for` kernels and compares
  vector output with scalar output, including `par simd for`;
- `bench/bce_fuzz.py` exists next to the BCE A/B and graph rewrite tools;
- fixtures carry `xfail:` markers that fail as `XPASS` when a bug is fixed.

Limits visible in Reference's own documentation: ASan does not understand logical
object boundaries inside custom virtual-memory arenas; the JIT disables
sanitizers; the suite does not benchmark serialization or thread queues; `words`
compares different hash functions; aggregate results combine the fastest Reference
implementation for speed with the lowest-memory implementation for memory, not
one implementation for both.

## 3. Reference benchmark methodology and the 16 workloads

The 16 benchmarks live in `bench/reference/`, `bench/cpp/` and `bench/rust/` and are
driven by `bench/run_bench.py`. Every implementation of one benchmark and size
must print identical checksum lines. A mismatch is reported and marks the rows as
not comparable. Timing is whole-process wall clock including input generation,
construction and teardown; two warm-up runs are discarded and the best of `reps`
(default 3) is reported. Peak RSS is measured for the same process. C and C++
use `-O2`; Reference is compiled to C with `-O2`; Rust uses
`rustc -O -C codegen-units=1`. C++ is split into idiomatic and expert tiers; Rust
rows are safe implementations, with a second representation only when semantics
or structure differ. Reference JIT rows are kept out of cross-language comparison
because the time includes compilation and TinyCC does not optimize.

The shared PRNG is xorshift64 over `u64`: XOR left 13, logical right 7, XOR left
17, then modulo for ranges. This makes input byte-identical across languages.

| Benchmark | Input sizes (small/medium/large) | Algorithm and data shape | What it tests |
| --- | --- | --- | --- |
| `sum` | 1M / 16M / 128M | Flat `i32` array from RNG, 8 passes adding `x ^ p`; prints length and total | Control: same scalar layout in all languages |
| `push` | 1M / 16M / 64M | Push `{key,val}` records; hold a reference to every 64th; scan items and marks | Reference stability under growth; vector/deque alternatives |
| `strlist` | 200k / 2M / 8M | Generate space-separated words, split into owned word list, 4 scans of length + first + last byte | Nested/contiguous string list vs per-string allocation |
| `records` | 500k / 4M / 16M | Build variant event log (Tick/Move/Say/Quit) with inline short text, aggregate 4 passes | Variable-size enums vs padded variants/allocations |
| `tree` | depth 16 / 20 / 24 | Complete binary tree of 12-byte nodes with relative links, sum 8 passes folding pass index | Pool construction, node size, O(1) teardown |
| `interp` | depth 16 / 20 / 24 | Expression tree (Num/Add/Mul/Neg), evaluate modulo 1,000,003 for 8 passes | Tag/case dispatch and compact node sizes |
| `graph` | V=100k / 500k / 2M | V vertices, 8V random edges, adjacency list or two-pass CSR, 4 BFS runs resetting `dist` | Incremental growth vs CSR locality; `checkfree` BFS |
| `words` | 500k / 4M / 16M | Skewed vocabulary/text, split words, open-addressed frequency map or std dictionary | Flat string keys, hash map growth and memory |
| `particles` | 100k / 1M / 4M | 200 steps of AoS `float3` gravity/integration/floor bounce, exact binary32; sum positions*16 | Flat float kernel, elementwise style, SIMD weakness |
| `sexp` | 20k / 100k / 300k | Generate forms up to depth 4, parse first-child/previous-sibling tree with inline symbol bytes, 4 walks | Parser, variable nodes, relative links, error path |
| `lru` | 2M / 8M / 32M | Skewed key lookups in capacity N/8 cache with linked-list recency and invalidation every 16th op | Out-of-scope free/reuse, pool-relative links, random access |
| `scene` | depth 12 / 14 / 16 | Scene graph with inline child arrays, 16 frames moving 1/7 of nodes and recomputing world transforms | Mutable tree, 117-byte nodes, checkfree matrix traversal |
| `calc` | 100k / 400k / 1.6M | Generate expressions, corrupt 1/4, recursive descent parse into per-input local pool, evaluate with `u64` wrapping and error codes | Short-lived parse trees, error propagation, pool reset |
| `bintrees` | depth 15 / 17 / 19 | Benchmarks Game binary trees: stretch tree, then many build/check/discard trees | Repeated alloc/free vs arena reset |
| `respond` | 100k / 400k / 1.6M | Build DTO or stream N JSON responses (name, items, SKU, qty, price), FNV-1a checksum | Inline DTO vs streaming; string/list/JSON work |
| `blur` | W=1024 / 2048 / 8192 | 16 passes of 3x3 Gaussian blur on W×W 8-bit image, ping-pong buffers | Flat integer stencil, bounds checks, aliasing, SIMD |

Representative C++/Rust differences found in the sources:

- `sum`: C++ vector with/without exact reserve; Rust collect exact size. All are
  flat scalar arrays.
- `push`: C++ indices for vector, real pointers for deque; Rust Vec + reserve with
  indices. Reference keeps typed references to every 64th item.
- `strlist`: C++ `vector<string>`, `vector<string_view>`, or flat offsets; Rust
  `Vec<String>` vs `Vec<&str>`. Reference owns inline strings in one block.
- `records`: C++ virtual + `unique_ptr`, `variant` + `string`, or `variant` +
  fixed 15-byte buffer; Rust enum + `String`; Reference variable-size enum.
- `tree`: C++ `unique_ptr`, new/delete, or arena indices; Rust `Box` vs arena;
  Reference node pool with relative links.
- `interp`: C++ virtual hierarchy, `variant` arena, or tagged union arena; Rust
  enum + Box or arena; Reference case functions over variable nodes.
- `graph`: C++ `vector<vector>`, CSR, or arena; Rust nested Vec, CSR, or arena;
  Reference one-pass linked edges or CSR with validated index types and checkfree BFS.
- `words`: C++ `unordered_map<string>`, `unordered_map<string_view>`, or open
  addressing; Rust `HashMap<&str>` or open addressing; Reference hand table or std
  dictionary. Hash functions differ, so timings include hash policy.
- `particles`: C++ AoS per-component, AoS elementwise, or SoA; Rust AoS
  elementwise or per-component; Reference AoS elementwise/per-component/parallel.
- `sexp`: C++ `unique_ptr` nodes + string or arena + `string_view`; Rust Box +
  String or arena + `&str`; Reference inline symbol bytes in variable nodes.
- `lru`: C++ `list` + `unordered_map` or arena + open addressing; Rust HashMap +
  arena or open-addressed arena; Reference slot pool + pool-relative links.
- `scene`: C++ `unique_ptr` children or arena + child indices; Rust Box children
  or arena + child indices; Reference inline 4-slot child reference array.
- `calc`: C++ `unique_ptr` + exceptions or arena + error codes; Rust Box/arena +
  `Result`; Reference local pool + `return from` error paths.
- `bintrees`: C++ new/delete or vector arena; Rust Box or Vec arena; Reference local
  pool reset per tree.
- `respond`: C++ DTO + string or streaming; Rust DTO + String or streaming; Reference
  inline DTO or streaming, both with FNV-1a over rendered bytes.
- `blur`: C++ flat indexing or row pointers; Rust flat indexing or row slices;
  Reference flat/row-slice/parallel+SIMD, with checkfree kernels.

## 4. Kode's existing coverage and gaps

Kode is a Rust-written AOT compiler that emits textual LLVM IR, asks clang for an
object and links an embedded Rust runtime archive. Source sizes in crates:
about 48.8k lines of Rust (kode-rt 10.4k, kode-sema 7.4k, kode-cli 7.3k,
kode-mir 6.8k, kode-syntax 4.3k, kode-llvm 2.1k, others smaller).

Compiler and runtime facts relevant to Reference:

- **Types:** `int` (64-bit signed only), `float` (64-bit), `bool`, `string`,
  `bytes`, lists, string-keyed maps, classes, interfaces, payload enums,
  optionals, generics, closures, tasks/channels. There are no `u8/i32/u32/u64/
  f32` user types; ADR 0043 documents `bytes` and checked `get`/`set`, but the
  fixed-width type surface is not finished.
- **Memory:** atomic reference counting with retain/release inserted in MIR,
  `weak` fields, opt-in exit-time single-thread cycle collector for class cycles,
  and leak checking with `KODE_LEAK_CHECK=1`. Strong cycles still leak by default;
  lists/maps values are not collected. There is no borrow checker, arena slot
  pool, relative reference, stack-pointer reset, or compile-time `checkfree`
  contract.
- **Optimization:** MIR `optimize()` currently does inlining (including one
  recursive inline), RC elimination, speculation and if-conversion. LLVM/clang
  provides loop and backend optimization. Bounds checks are emitted by LLVM
  lowering and simplified by clang/LLVM where it can prove them; Kode has no
  `--bce-test`, BCE annotation or user-visible bounds-check analysis.
- **Concurrency:** `spawn`/`await`, `Task<T>`, `Channel<T>` with sendable scalar
  payload restriction; atomic reference counts; no `par for` or custom worker
  pool API, no shared mutable class/list across tasks.
- **Stdlib/runtime:** strings, lists, maps, JSON, HTTP/TLS, PostgreSQL, math,
  time, files/process, SHA-256/base64, builders; no slot/slice pool, no
  variable-size inline enum/struct layout, no SIMD or `simd for`.

Existing Kode verification in the fetched tree:

- 159 `run-pass`, 279 `compile-fail`, 5 `compile-pass`, 45 `stdlib` fixtures and
  2 `kode-test` files; 398 Rust `#[test]` functions;
- conformance, memory-safety, LLVM conformance, robustness, LSP, formatter,
  diagnostics and package integration tests;
- 5 cargo-fuzz targets (`lexer`, `parser`, `sema`, `mir`, `mir_verify`) and a
  seeded fuzz-smoke script; no runtime/network fuzzing;
- CI on Linux/macOS/Windows plus Linux ASan/UBSan/TSan sanitizer matrix,
  self-host parity gates, installers and release checks;
- existing benchmark suite (`benchmarks/run.py`, five programs with Kode/C/C++/
  Rust/Go/Node/Python rows) measures wall time, peak RSS, binary size and compile
  time but has no correctness oracle cross-check beyond expected program output.

Gaps against Reference's methodology:

1. No common cross-language benchmark corpus with strict checksum equality and
   correctness-before-timing.
2. No Go-like fixture categories for lifetimes/references, storage, BCE
   expectations, differential SIMD, or three-stage self-compilation (Kode has
   self-host parity gates but not a self-hosted code generator fixed point).
3. No `par for`, pools, relative references, variable-size enum layouts or
   user-facing SIMD, so several Reference benchmark shapes cannot be reproduced
   faithfully for performance; they can still be reproduced with equivalent Kode
   algorithms only where semantics and checksums are preserved.
4. Kode has only signed 64-bit ints/floats, so Reference's `u64` PRNG, `u32/i32`
   arrays, `f32` math and unsigned checksums need either exact emulation or an
   explicit unsupported marker. This audit uses exact 64-bit bit-pattern
   emulation for the shared RNG where possible and marks layouts for which no
   honest performance comparison exists.
5. Kode's leak checks are process-exit balance checks, not memory sanitizers in
   every run; sanitizer CI is Linux-only and instruments generated code, not the
   Rust runtime. No evidence supports claiming Kode is safer than Rust overall.

## 5. Reference-to-Kode mapping (test groups and benchmarks)

### Test architecture mapping

| Reference check | Kode equivalent today | Adoption decision |
| --- | --- | --- |
| Positive fixtures parse/dump/typecheck + run at O0/O2 | run-pass `.kode`/`.out`, `kode tokens/ast/mir`, LLVM conformance | Direct: add isolated source-equivalence and output tests |
| `errors*/` and recovery fixtures | compile-fail `.kode`/`.err`, JSON diagnostics, robustness tests | Adapt: add type/diagnostic, recovery and JSON checks |
| `lifetimes/` reference-root and live-shrink tests | RC leak checks, memory-safety and weak tests | Adapt: ownership/weak/cycle/leak tests; no static root system |
| `storage/` relative refs, pools, serialization | none (lists/maps only) | Unsupported feature; document gap |
| `runtime/` diagnostics, bounds/size checks | runtime error tests, sanitizer suite | Adapt: bounds, division, overflow, conversion, error handling |
| `threads/` workers/queues/lifecycle | channels/tasks tests, concurrency tests, TSan CI | Adapt: spawn/await/channel stress and TSAN-compatible checks |
| `optimizer/` inlining, tail calls, BCE | MIR optimizer tests, LLVM conformance | Adapt: differential outputs across `--opt=none`, `--debug`, `--release`; BCE property unsupported |
| `codegen/` layout/evaluation order/aliasing | `.txt` IR/LLVM tests, MIR dumps | Adapt: evaluation order and representation probes |
| `coroutines/` | none (threads/tasks only) | Unsupported; document |
| `reference_in_reference/` | selfhost stage gates, no codegen fixed point | Partial: reuse selfhost gates where available; no fixed-point codegen |
| `threads` `REFERENCE_THREADS=1` parity | TSan and repeated concurrency outputs | Adapt via repeated task/channel runs; no `par for` |
| `lsp/` protocol fixtures | `crates/kode-cli/tests/lsp.rs`, `kode lsp` | Adapt: protocol smoke with initialize/diagnostics/edit/shutdown |
| `spmd_fuzz.py`, `bce_fuzz.py` | cargo-fuzz targets + fuzz-smoke | Adapt: mutation stress smoke; SIMD differential unsupported |
| ASan/UBSan/TSan + bootstrap | Kode sanitizer matrix + selfhost parity | Keep existing; record what cannot be run locally |
| cross-platform CI | Linux/macOS/Windows CI | Runner is portable; local macOS only; mark Linux/Windows not re-run |

### Benchmark mapping

All 16 benchmark algorithms are audited above. In the isolated benchmark suite,
every benchmark gets a Go-like small/medium/large manifest, a C++ reference row,
a Rust reference row and a Kode row only when an exact-checksum translation is
possible. The C++/Rust rows are adapted from Reference's referenced benchmark
implementation algorithms into the isolated `benchmarks/reference/` directory, with
an explicit C++ variant and Rust file selected per workload; the Kode rows are
translations. If Kode cannot express a required type or semantics without
changing the checksum, the row is marked unsupported or adapted with the
limitation stated explicitly. Large sizes are not simplified.

## 6. Proposed implementation order

1. **Isolated audit and harness** (`benchmarks/reference/` and `tests/parity/`):
   manifest, raw JSON result schema, compile/run/validate/time/RSS loop, skip
   reasons, checksum comparison before timing.
2. **Correctness test groups**: compiler/typechecking, runtime/errors, memory and
   allocation, bounds/reference validity, concurrency, optimization differential,
   fuzz/stress, SIMD (explicit skip), tooling/LSP, cross-platform matrix.
3. **Reference implementations**: shared RNG helpers for Kode bit-pattern `u64`
   emulation, C++ and Rust; validate small-size outputs against Reference's original
   C++ variants used only as an external oracle.
4. **Benchmark translations**: `sum`, `push`, `strlist`, `records`, `tree`,
   `interp`, `graph`, `words`, `particles`, `sexp`, `lru`, `scene`, `calc`,
   `bintrees`, `respond`, `blur`, in order of representation difficulty.
5. **Run on local toolchains** (macOS arm64, clang, rustc, Kode release), report
   every pass/failure/skip, and update the report with results and limitations.
6. Only after that consider compiler/runtime changes, with separate ADRs and
   measurements; none are made in this audit.

## 7. Claims discipline

- No result in this work supports "Kode is faster than C++/Rust" globally; report
  per-workload wins, losses and inconclusive results, and only after correctness.
- Kode's memory model has no borrow checker and known strong-cycle leaks; this
  audit does not claim stronger memory safety than Rust. Claims are limited to
  observed tests and runtime guarantees (atomic RC, weak fields, leak checking).
- Unsupported Reference features (fixed-width integer types, `f32`, variable-size
  enums, pools, relative references, `par for`, SIMD, coroutines, sanitizer
  instrumentation of the Kode runtime) are limitations, not passes.

## 8. Local results (post-audit)

The isolated implementation and test work was completed after this initial
report. Full results, mapping, instructions and limitations are in
`docs/audits/parity-results.md`; benchmark details and raw JSON are in
`benchmarks/reference/report.md` and
`benchmarks/reference/results/local-small.json`.

- Parity test groups: **24 passed, 0 failed, 4 skipped** on macOS arm64. The
  skips are SIMD (Kode has no SIMD feature), full cargo-fuzz (not installed;
  deterministic mutation stress ran instead), and Linux/Windows runtime checks
  (not available on this host).
- Benchmark small-size run: **47 correctness-gated timed rows** (`15 Kode`, `16
  C++`, `16 Rust`) matched the Reference oracle; `particles` Kode was skipped because
  Kode lacks `f32` and the f64 adaptation differs by one in the checksum.
- Kode was slower than both C++ and Rust in every supported small-size row in
  this run. Medium and large sizes were not run; no extrapolation or general
  performance/safety claim is made.
- Temporary reference repository sources and probes were removed before commit;
  none of those files are part of the deliverables.
