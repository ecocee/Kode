# 0076 — C FFI pointers, string parameters and named callbacks

Status: accepted
Date: 2027-01-02.

## Context

ADR 0062 added a scalar-only `extern fn` boundary (`int`, `float`, `bool`
and unit). Games and other programs still need to call C libraries such as
raylib, whose APIs take `const char *`, opaque pointers and function
pointers. Rejecting all of them forced a handwritten C bridge around every
library.

The memory model has no general borrow or ownership transfer rule for C
memory, so this slice adds only the parts whose ownership is clear:
temporary string copies, opaque pointers and named callbacks.

## Decision

1. **`ptr` is an opaque C pointer.** It is a scalar value (not reference
   counted) that can be a parameter, result, local variable or field. `none`
   is a null pointer; `==` and `!=` compare pointers or a pointer with
   `none`. There is no dereference, pointer arithmetic, integer conversion
   or automatic free. C owns any pointer it returns.
2. **`string` is allowed as an `extern fn` parameter.** The compiler copies
   the Kode string bytes to a temporary NUL-terminated buffer before the C
   call and frees it after the call. The C function must not keep the pointer
   beyond the call. String returns are still **E0427**: the runtime cannot
   know who owns a returned C buffer yet.
3. **Callbacks are named free functions.** An `extern fn` parameter may have
   a function type such as `fn(int) -> int` or `fn(int) -> nothing`, with
   scalar or `ptr` parameters and a scalar, `ptr` or `nothing` result. Only a
   named free function is passed, as its code address; capturing closures are
   rejected with **E0208**. C must call it only while the program is alive,
   and a callback must not throw.
4. **ABI and warnings.** `ptr` and callback addresses are pointer-sized
   values (64-bit on supported native targets). `int` is 64-bit (`long long`
   in C), `float` is `double`, `bool` is `_Bool`/`i8`. As with ADR 0062, the
   programmer must match the real C signature; a wrong declaration can
   corrupt memory.
5. **Diagnostics.** **E0427** narrows to unsupported extern types (lists,
   maps, classes, optionals, `bytes`, string returns and complex callbacks).
   **E0208** reports a non-named callback argument.
6. **No layout change.** Kode strings keep their existing layout. The
   temporary C copy is allocated by the runtime (`kode_str_cstr`) and freed by
   `kode_cstr_free`. Programs that do not use the new FFI forms emit the same
   IR as before.

## Consequences

- Real C functions taking strings, pointers and scalar callbacks can be
  called directly; `crates/kode-cli/tests/ffi.rs` tests them against a fixture
  library.
- Structs by value, string returns, buffer ownership transfer, callback
  arguments with strings, and capturing callbacks remain out of scope. Those
  need their own ownership rules and ADR.
- The self-hosted name checker accepts the same extern types and reports the
  same E0427 messages. The self-hosted code generator still has no FFI.

## Alternatives rejected

- **Make every Kode string NUL-terminated permanently.** This would change
  every string allocation and literal, and still would not solve returned C
  strings or ownership.
- **Expose Kode string pointers directly.** C could mutate or retain a
  reference-counted object, breaking the memory model.
- **Allow arbitrary closures as callbacks.** A closure needs its captured
  environment passed alongside the code address; C libraries do not provide
  that channel.
