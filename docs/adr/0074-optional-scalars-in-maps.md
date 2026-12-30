# 0074 — Optional scalars in maps

Status: accepted. Date: 2026-12-30.

## Context

Optional numbers and bools (`int?`, `float?`, `bool?`) are stored as a pair: the
value and a `present` flag (ADR 0024, ADR 0041). They work as locals, class
fields, parameters, returns, list items (ADR 0058) and closure captures (ADR
0072). A map value was one 8-byte slot, so `{string: int?}` was still rejected
with `E0219`.

Issue #112 asked for optional scalars in maps. Maps need the same unboxed pair
as lists and fields so a nullable map value does not allocate on every write.

## Decision

A map of an optional scalar is a **wide map**: each value occupies two `u64`
slots in `MapInner.vals` — the value first and the `present` flag second — so
16 bytes per entry. The header keeps one low kind (`MAP`) and sets the existing
`WIDE` kind bit (`1 << 10`), with `ITEMS_ARE_REFS` clear because optional
scalars own no references.

- **Layout.** Normal maps keep one `u64` slot per value and the same
  `MapInner` struct size. A wide map has `keys.len()` entries, `vals.len() ==
  keys.len() * 2`, and flag values 0 (none) or 1 (present). Keys are strings and
  stay reference counted.
- **Runtime functions.**
  - `kode_map_new_wide()`
  - `kode_map_set_wide(p, key, value, flag)` and
    `kode_map_set_wide_owned(p, key, value, flag)`
  - `kode_map_get_wide_value(p, key, line)` and
    `kode_map_get_wide_flag(p, key, line)`
  - `kode_map_val_at_wide_value(p, i)` and
    `kode_map_val_at_wide_flag(p, i)`
  - `kode_map_values(p)` returns a wide list of value/flag pairs;
    `kode_map_remove(p, key)` removes the value and flag together.
- **MIR.** New `RtFn` variants (`MapNewWide`, `MapSetWide`,
  `MapSetWideOwned`, `MapGetWideVal`, `MapGetWideFlag`, `MapValAtWideVal`,
  `MapValAtWideFlag`) carry the pair through literals, reads, writes and
  `for k, v in m`. `v` is the same optional-scalar pair as a local, so `??`,
  `!`, `== none`, printing and narrowing behave identically.
- **Checker.** `TypeAnnKind::Map` allows an optional scalar value type. Map
  literals infer `{string: T?}` when values mix `none` with a scalar `T`, and
  annotated literals (including `{}` and all-`none` maps) retype to the declared
  wide layout.
- **Printing.** `repr_descriptor` already maps `Type::Opt(scalar)` to
  `i?`/`f?`/`b?`; the formatter reads map entries with their flags, so
  `{"a": none, "b": 4}` prints `none` separately from `false` or `0`.
- **Rules.** Replacing or removing a value replaces or removes its flag in the
  same step. The flag is a scalar, never retained or released. A missing key
  raises the existing fatal map error. No new object kind or box is added.

## Alternatives

- **Keep rejecting maps (`E0219`).** No change, but issue #112's common lookup
  table shape would still need a sentinel or wrapper class.
- **Box the pair per entry.** Simplest layout change, but allocates on every
  map write; rejected for the same reason lists and fields do not box.
- **Pack value and flag into one word.** Loses range for `int?` and needs
  per-type unwrap code; rejected (ADR 0024).
- **Widen every map.** Doubles value memory for all maps; rejected in favor of
  the `WIDE` kind bit.

## Consequences

- `{string: int?}`, `{string: float?}` and `{string: bool?}` compile and work
  with literals, indexing, assignment, iteration, printing, `values()` and
  `remove()`. `E0219` no longer fires for a map value type.
- A wide map costs 16 bytes per value instead of 8; normal maps keep their
  one-slot layout and `MapInner` size.
- Runtime map symbols are added to the backend ABI table and the self-hosted
  `abi.kode` mirror.
- Tests: `tests/run-pass/optional_scalar_maps.kode` (none/present values,
  int/float/bool, dynamic keys, literals, printing, iteration, `values()` and
  `remove()`, leak-checked). Closed-capture tests are in
  `tests/run-pass/optional_scalar_closures.kode`.
- Size and memory measurements are recorded in `benchmarks/report.md`.
