# ADR 0052 — Database support architecture (compiler-independent)

Status: Accepted

## Context

Kode's PostgreSQL support currently lives inside the compiler runtime
(`crates/kode-rt/src/pg*.rs`) and the builtin standard-function table
(`crates/kode-sema/src/std_fns.rs`). This couples the compiler to a database
technology and prevents independent evolution of the driver. The production
readiness and architecture plans require the compiler to stay database-free.

## Decision

1. The compiler, MIR, LLVM backend, and core runtime remain free of database
   dependencies.
2. PostgreSQL support moves to an official, independently versioned package
   (`kode-pg`) that uses only public language and runtime capabilities.
3. The built-in `pg_*` functions are retained for compatibility and frozen as
   the initial contract of `kode-pg`; migration is staged and non-breaking.
4. The stable boundary is the package API documented in `docs/database.md`.
5. The driver uses a native wire-protocol implementation first; an external
   native library remains an option with documented trade-offs.
6. Other databases follow the same package pattern without compiler changes.

## Consequences

- Compiler stays small and database-free.
- Driver becomes replaceable and independently maintainable.
- Current built-in API must be preserved during migration.
- No compiler semantics, runtime ABI, memory model, or public API changes are
  required for this decision.

## Alternatives considered

- Keeping PostgreSQL in the core runtime: rejected, because it couples the
  compiler to a database and blocks independent driver evolution.
- Using an external native library immediately: deferred; trade-offs documented
  in `docs/database.md` section 8.