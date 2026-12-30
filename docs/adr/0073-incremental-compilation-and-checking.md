# 0073 — Incremental checking and compilation caches

Status: accepted. Date: 2026-12-30.

## Context

Every `kode check`, `kode build`, `kode run` and `kode test` reparsed every
imported file, type-checked every body, lowered the whole program, asked clang
for one whole-program object and linked again. A one-line body edit paid the
same cost as a clean build. The compiler has no separate compilation model:
`driver::load` merges imports into one `Program`, `kode_sema::check` checks the
whole merged program, and `kode-llvm` emits one module for the whole MIR.
`kode test` compiles and runs each test file independently.

The cache must not change language behavior or hide stale diagnostics. A cache
hit is only allowed after validating the inputs that produced it, and every
cache failure must fall back to the existing full pipeline. The project keeps
its dependency set minimal, so the cache format is a small line-oriented text
format rather than a new serialization dependency.

## Decision

Keep the existing compiler architecture and add content-addressed caches in
`kode-cli`, keyed by hashes of the compiler binary, the source graph, the
manifests/lockfile that affected loading, and the build options. The cache
root is the user cache directory (`~/Library/Caches/kode/incremental` on macOS,
`%LOCALAPPDATA%\kode\incremental` on Windows, `$XDG_CACHE_HOME/kode/incremental`
or `~/.cache/kode/incremental` elsewhere). `KODE_INCREMENTAL_CACHE=<dir>`
overrides it, `KODE_INCREMENTAL_CACHE=off`/`0` disables it, and `--no-cache`
disables it for one run. Cache read/write errors are ignored so they can never
fail a compile.

### Module graph metadata

`driver::load` now returns the graph it actually loaded: ordered source files
with content hashes, import edges, watched import-resolution paths (paths whose
existence or absence decided an import), and package manifests plus
`kode.lock`. A stored graph is valid only when every source hash, manifest
hash and watched path still matches. This catches edits, new files that shadow a
package import, removed files, manifest/lock changes and branch switches.

### Incremental checking

`kode check` stores, per entry file, cached diagnostics as per-file local
spans, per-file interface hashes, declaration names, the throw-status map, and
the files that mention generics.

- **Warm:** if the compiler/config and whole graph still match, cached errors
  or warnings are rendered against the freshly validated source map without
  parsing or checking.
- **Selective:** if only bodies changed (interface hashes of changed files are
  unchanged), `kode_sema::check_selective` checks the changed files and the
  unchanged files whose text mentions a declaration name from a changed file,
  plus the entry file's top-level statements when it changed. Skipped bodies get
  their throw status from the cached map. Cached diagnostics for unaffected
  files are merged with new diagnostics from checked files.
- **Full fallback:** declaration/collect errors, interface changes (signatures,
  fields/defaults, enums, interfaces, imports, const values, const-function
  bodies), changed files that use generics (instantiation diagnostics can live
  in the generic declaration's file), a missing cached throw status, or any
  throw-map change runs the full check and replaces the state. Diagnostics are
  stored even when errors exist so correcting one file cannot lose warnings in
  another.

### Per-function objects

For clang builds without debug info, wasm, or `KODE_LLVM_KEEP_IR`, lowering
still produces whole-program MIR, but the backend emits partial LLVM modules
for groups of up to 128 MIR functions/thunks/closures/fnvals, plus one shared
strings module. Grouping avoids clang's fixed per-input overhead on a cold
build, while each function's normalized MIR still hashes into its group key so
a one-body edit changes only one small partial object.

- String globals use content-derived symbol names (`kode_str_<sha256>`) so a
  function object can refer to strings in the shared object.
- A partial module declares only the user, runtime-named and extern symbols it
  actually references. Its cache key covers the compiler/target/options and the
  normalized MIR of every function in the group (operands and callees by
  symbol/content/signature, ignoring source lines and local names), including
  referenced signatures. Unchanged groups therefore keep their key when
  unrelated functions or test files change.
- Missing objects are compiled in one `clang -c a.ll b.ll ...` invocation.
  Objects are written atomically to the cache. `kode-link` and
  `kode-toolchain` link an ordered list of objects; the existing single-object
  APIs call the list path with one object.

The whole-module path remains for debug/wasm/KEEP_IR and for non-clang managed
codegen, and any partial-cache error falls back to it.

### Executable and test result caches

`kode build` and `kode run` cache the linked executable by graph hash, compiler
identity, target, mode, optimization/debug flags, sanitizer, codegen driver,
release/strip flags, link arguments, runtime identity and link-affecting
environment (`KODE_RT_LIB`, strip/wasm/CLI overrides). A warm build copies the
cached executable; a warm run executes it. `KODE_LINK_MAP` and
`KODE_LLVM_KEEP_IR` bypass these caches so their side outputs are not skipped.

`kode test` caches each passing test file's captured stdout/stderr under the
same graph/config key with `Mode::Test`. A stale pass is removed when the same
key fails; failing runs are never cached and are always rerun. Passing output
is replayed for unchanged test graphs while changed or failing files rebuild
and run. Tests that depend on external state can opt out with `--no-cache`.

## Alternatives

- **Timestamp-only invalidation.** Fast to implement, but wrong across branch
  switches, restored files, clock skew and same-second edits. Content hashes
  cost one read per file and are exact.
- **Cache whole-program objects only.** Reuses everything on a warm unchanged
  build but still recompiles every function after a one-line edit. The shared
  string object and small partial modules make a changed body recompile only
  its group without changing MIR or the language.
- **Incremental parsing/type-checking all stages from day one.** The merged
  `Program` and whole-program MIR are load-bearing for name resolution, generic
  instantiation and ownership. Selective semantic checking with full-MIR
  lowering keeps correctness while avoiding most checking and codegen work;
  parsing remains whole-graph.
- **External incremental build engine or serialization crate.** New
  infrastructure and dependencies for a feature the CLI can own with content
  hashes and a small text format.

## Consequences

- Warm checks of an unchanged graph avoid parsing and checking; one-body edits
  check only affected files and reuse unaffected diagnostics and throw status.
- Warm builds/runs avoid compilation and linking; one-body edits reuse
  unaffected function objects and compile only changed units plus the strings
  table when strings changed.
- Changed test files recompile and run while unchanged passing test graphs
  replay their output.
- Cache correctness follows content hashes, so branch/config/manifest changes
  and clean builds are safe; deleting the cache directory is always safe.
- Generic-using changed files, debug builds, wasm, and non-clang codegen fall
  back to full checking or whole-module compilation; they remain correct but
  less incremental.
- The cache stores many small object files for large programs; disk use grows
  with the number of distinct function versions and is not garbage-collected
  automatically yet.
- Measured results are recorded in `benchmarks/report.md`; the benchmark driver
  is `benchmarks/incremental/run.py`. Tests are in
  `crates/kode-cli/tests/incremental.rs`.
