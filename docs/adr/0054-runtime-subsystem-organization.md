# ADR 0054: Runtime subsystem organization

Status: **accepted** for the repository restructure.

## Context

`crates/kode-rt/src/` has 29 files in one folder. Allocation and reference
counting, strings, lists, maps, JSON, HTTP, TLS, PostgreSQL, channels, processes
and time all sit side by side. The C ABI is correct, but the internal layout
gives no boundary for ownership, tests or review.

## Decision

1. Split `crates/kode-rt/src/` into internal subsystems:
   - `core/` — object header, reference counting, allocation, weak references,
     leak counter.
   - `text/` — strings, buffers, formatting.
   - `collections/` — lists, maps.
   - `json/` — value, builder, parser, encoder.
   - `net/` — channels, tasks, HTTP wire, TLS, client, router.
   - `pg/` — PostgreSQL protocol, SCRAM, URL, wire, pool.
   - `system/` — files, processes, clock, math.
2. These are Rust modules, not crates. A module may use `core/`; `core/` may not
   use any other subsystem.
3. Every exported `extern "C"` symbol keeps its name and signature. File moves
   do not change the ABI.
4. `crates/kode-rt/README.md` lists each subsystem, its responsibility, its
   dependencies and its ABI surface.
5. Cross-subsystem calls go through the public Rust functions, not through
   `extern "C"` symbols, when both sides are inside the runtime.

## Consequences

- The ABI is unchanged; only `mod` declarations and `use` paths move.
- A subsystem can be tested in isolation, which is a prerequisite for the
  Kode-source standard library.
- Splitting a file that is already cohesive (for example `http_wire.rs`) is not
  required by this ADR; do it only when a clear boundary exists.

## Alternatives considered

- One crate per subsystem: rejected for now; it multiplies manifests and
  complicates the single runtime archive.
- Leave the flat layout: rejected; it blocks discoverability and test isolation.
