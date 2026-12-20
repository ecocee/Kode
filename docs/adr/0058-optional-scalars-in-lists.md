# 0058 — Optional scalars in lists

Status: accepted. Date: 2026-12-17.

## Context

Optional numbers and bools (`int?`, `float?`, `bool?`) are a pair: the value and
a `present` flag (ADR 0024, ADR 0041). They work as locals, class fields,
parameters and returns. A list item was one 8-byte slot, so a list of an
optional scalar was still `E0219`.

ADR 0024 and ADR 0041 both deferred this shape: making `[int?]` work means
changing the element layout of a list, which touches allocation, indexing,
assignment, slicing, printing and every list operation.

## Decision

A list of an optional scalar is a **wide list**: each item occupies two `u64`
slots — the value at offset 0 and the `present` flag at offset 8 — so 16 bytes
per item. The list keeps one element count; `len` and `cap` count items, not
slots.

- The list is marked with a new kind bit, `WIDE = 1 << 10`, distinct from
  `PACKED1` (`1 << 9`) used by bool lists. A list is never both.
- The element type is `Type::Opt(scalar)` (`int?`, `float?` or `bool?`). The
  checker allows it in `TypeAnnKind::List` (E0219 stays only for maps).
- The value/flag pair is unboxed: no allocation per element, no box, no
  indirection. The flag is a `u64` (0 = none, 1 = present) for simple
  alignment.
- Runtime functions: `kode_list_new_wide`, `kode_list_push_wide(p, value, flag)`,
  `kode_list_get_wide_value(p, idx, line)`, `kode_list_get_wide_flag(p, idx, line)`,
  `kode_list_set_wide(p, idx, value, flag, line)`, `kode_list_slice_wide`.
- MIR lowering uses wide variants of `RtFn` (`ListNewWide`, `ListPushWide`,
  `ListGetWideValue`, `ListGetWideFlag`, `ListSetWide`, `ListSliceWide`) with the
  same arities as their counterparts.
- `repr_descriptor` maps `Type::Opt(scalar)` to `i?`/`f?`/`b?`, so `print` and
  `${}` work. The formatter reads the pairs as `WidePair`.
- Slicing copies pairs; `for x in xs` hands back the value and flag as a pair
  so `??`, `!`, `== none` and narrowing work as for a local.
- `assignable` allows `[T]` → `[T?]` for optional scalars, so a plain list can
  be used where an optional-scalar list is expected.

Maps of optional scalars remain `E0219`. A map value is one slot and would
need the same widening or a box; that is a follow-up.

## Consequences

- `[int?]`, `[float?]` and `[bool?]` now compile, run and print:
  `[none, 4, none]`.
- A wide list costs 16 bytes per item instead of 8; `len`/`cap` still count
  items.
- `WIDE` and `PACKED1` are mutually exclusive flags; `drop_list` handles wide
  lists by freeing `len * 2` slots.
- Closure capture of an optional scalar is still `E0219` (ADR 0028): the pair
  does not fit one capture slot.
- Map/filter callbacks on wide lists keep their element type; creating the
  output list widens it when the result is an optional scalar.

## Alternatives

- **Box the pair per element** (as ADR 0041 does at a call boundary). Simplest
  representation but allocates on every push and loses the memory budget; rejected
  for the same reason boxing was rejected for locals.
- **Pack value and flag into one word.** Loses range for `int?` and needs
  per-type unwrap code; rejected (ADR 0024).
- **Widen every list.** Would double memory for all lists for one optional
  shape; rejected in favor of a kind bit.