# 0077 — C structs by value in `extern fn`

Status: accepted
Date: 2027-01-02.

## Context

ADR 0076 added scalar, pointer, string and callback parameters to `extern fn`,
but structs still had no C ABI mapping. Libraries such as raylib pass small
value types (`Color`, `Vector2`, `Rectangle`) by value, so every call needed a
hand-written C bridge.

## Decision

1. **Declaration syntax.** A C struct type is declared with
   `extern struct Name { field: type ... }`. Fields may use `u8`, `i8`, `u16`,
   `i16`, `u32`, `i32`, `u64`, `i64`, `f32`, `f64`, `bool`, `ptr`, `int`,
   `float`, or another `extern struct`. Fields have no default value and no
   methods; the declaration only fixes the layout.

2. **Type system.** Sema adds `Type::CStruct(String)` and MIR adds
   `Ty::CStruct(usize)`. C structs are value types: they are not reference
   counted and are copied on assignment, like `int`.

3. **Construction and field access.** A value is built with a constructor call
   `Name(field: value, ...)` and read with `value.field`. The compiler lowers
   construction to `insertvalue` and field reads to `extractvalue`.

4. **ABI.** C structs are passed and returned by value according to the same
   rules as ADR 0076: the programmer must match the real C signature. Fixed
   width field types are converted to and from Kode's `int`/`float` at the
   boundary (`u8`/`i64` truncation, `f32` truncation/extension, `ptr`
   conversion).

5. **Restrictions.** C struct values cannot be compared with `==` or `!=`,
   cannot be printed, and cannot be stored in classes, lists, maps or
   optionals. They may be used in locals, parameters, returns and extern calls.
   Nested `extern struct` fields are supported.

6. **Diagnostics.** `E0427` still rejects unsupported extern types. Comparing
   two C struct values reports `E0427` with the message "C struct values cannot
   be compared with `==` or `!=`". Printing a C struct reports `E0203`.

## Consequences

- raylib value types can be declared and passed directly, removing the need for
  a C bridge for those calls.
- C structs remain value types with no ownership rule; returning or storing
  them in Kode collections is still out of scope.
- Self-hosted name checking accepts the same declarations; the self-hosted
  code generator still has no FFI.