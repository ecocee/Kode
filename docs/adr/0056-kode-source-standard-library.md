# ADR 0056: Kode-source standard library architecture

Status: **accepted** for the repository restructure; implementation is staged.

## Context

The standard library is not `.kode` source. `crates/kode-sema/src/std_fns.rs`
lists about 90 runtime functions, `crates/kode-rt/src/` implements them in Rust,
and `crates/kode-sema/src/modules.rs` maps `json`, `http`, `pg`, `fs`, `time` and
`math` to those rows. There is no `std/` directory. The parser only accepts
`import "path"` (`crates/kode-syntax/src/parser/item.rs:432`), so `import math`
is not valid Kode.

A Kode developer cannot open a `.kode` file to read a library API.

## Decision

1. Add a `std/` source tree of `.kode` modules. These are ordinary Kode files
   that compose the existing native primitives; they do not reimplement memory,
   OS, network or database code.
2. Load `import "std/<module>"` through the existing path resolver. The sources
   are embedded in the `kode` binary at build time (`include_str!` in
   `crates/kode-cli`), and `driver.rs` resolves a `std/` prefix from that
   in-memory table before it reads the disk. No new import syntax is added.
3. Keep the current free functions and namespace aliases (`json.parse`,
   `math.sqrt`, ...) working. The `.kode` modules are an additional, documented
   layer, not a replacement.
4. Start with modules that are pure composition and need no new primitives:
   `std/math`, `std/strings`, `std/collections`. Then add `std/json`,
   `std/filesystem`, `std/process`, `std/time`. Networking and HTTP follow only
   when the primitive surface is stable.
5. A module's documentation states its implementation language, source path,
   native dependencies, public API and status. A module is "Kode" only when its
   behavior is in `.kode` source; a thin wrapper over a Rust primitive says so.
6. PostgreSQL stays outside the compiler. It is exposed through the independent
   `kode-pg` package architecture (PR #38, ADR 0052). The compiler and `std/`
   must not depend on it.

## Consequences

- Existing programs keep working; the new import path is additive.
- `std/` files are the readable API surface, while `kode-rt` stays the narrow
  native layer.
- Embedding the sources keeps a single self-contained binary.
- The self-hosted compiler does not need to understand `std/` at first; its own
  `from "./..."` imports are unchanged.

## Staged plan

1. Add the loader path and one module (`std/math`) behind a test.
2. Add `std/strings` and `std/collections`.
3. Add the remaining composed modules once each has a test and a doc page.
4. Keep a compatibility table of global name → namespace alias → `std/` module.

## Alternatives considered

- Rewrite the runtime in Kode: rejected; the runtime needs `unsafe` and OS calls.
- A registry package: rejected for now; it needs network and supply-chain rules.
- New `import math` syntax: rejected; it changes the language and is unnecessary.
