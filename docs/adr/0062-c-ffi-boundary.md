# 0062 — C FFI boundary (`extern fn`)

Status: accepted; extended by ADR 0076 (`ptr`, string parameters, named callbacks)
Date: 2026-12-17.

## Context

Kode had no user-facing C FFI. `extern fn` was a parse error, and the only
foreign boundary was the runtime's own `extern "C"` ABI. The memory-safety
audit (Finding M6) records the gap and the ownership risks that a full C
surface would create: raw pointers, borrowed buffers, returned ownership and
destroy callbacks do not fit the current semantic model.

User programs still need to call existing C libraries and OS entry points. A
small, scalar-only boundary is useful now and does not weaken the safe
language.

## Decision

1. **Syntax.** A free declaration names a C symbol and has no body:

   ```
   extern fn llabs(x: int) -> int

   extern fn fixture_add(a: int, b: int) -> int
   ```

   `extern` is contextual: it is a keyword only directly before `fn`, so it
   remains a usable identifier and the token stream of existing programs does
   not change. `pub extern fn` is allowed like any other item.

2. **Supported types.** Parameters and the return type are `int` (64-bit
   integer), `float` (C `double`) or `bool` (C `_Bool`, passed as `i8`). A
   declaration without `->` returns nothing. Strings, lists, maps, classes,
   optionals, function values and channels are **E0427** in this slice: Kode
   strings are reference-counted objects, not `char *`, and there is no
   pointer or buffer ownership model yet.

3. **Calls and ABI.** A direct call `f(...)` emits the normal C symbol name with
   the C calling convention. Arguments and results are scalar values; no
   reference count is retained or released across the boundary. `extern fn`
   names cannot be used as function values, methods or callbacks yet.

4. **Linking.** `kode run` and `kode build` accept repeatable
   `--link-lib <name>` (passed as `-l<name>`) and `--link-search <dir>` (passed
   as `-L<dir>`). The target's own system libraries are still linked, so libc
   entry points such as `llabs` need no extra flag. A missing symbol is the
   linker's error and names the symbol.

5. **Diagnostics.** **E0427** is used for a parameter or return type outside
   the supported set. **E0428** is used for a duplicate name, a clash with
   another declaration or built-in, or a name that starts with `kode_`
   (reserved for the runtime). Argument count and type errors reuse **E0207**
   and **E0208**.

6. **Safety boundary.** `extern fn` is an explicit unsafe boundary. Kode checks
   the declared scalar types, but the programmer is responsible for matching
   the real C signature (for example `long long`, not `int`, for a 64-bit
   parameter). A wrong declaration can corrupt memory or crash the process.
   The language's ownership and reference-counting guarantees do not extend
   into the C function. Do not pass addresses of Kode objects until a pointer
   model is approved.

7. **No default change.** Programs that do not declare `extern fn` emit the
   same IR and link the same way as before. Runtime ABI 0006 and the object
   layout are unchanged.

## Consequences

- Real C functions with scalar signatures can be called and tested against a
  fixture library (`crates/kode-cli/tests/ffi.rs`).
- Memory management of foreign allocations and callbacks remains out of scope
  and needs its own ADR. Linker metadata may move into `kode.toml` later.
- The self-hosted parser does not parse `extern fn` yet; existing oracles are
  unchanged.

## Alternatives rejected

- **Exposing raw pointers and `char *` now.** Without a borrow and ownership
  model this would make safe Kode values corruptible from C.
- **A manifest-only link list first.** Command-line flags make the first slice
  testable without a package-format change; a manifest field can follow.
- **Treating `extern fn` as a normal Kode function.** Its body is absent and
  its ABI differs, so keeping it a separate declaration keeps MIR and LLVM
  explicit.
