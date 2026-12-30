# 0072 — Optional scalars in closure captures

Status: accepted. Date: 2026-12-30.

## Context

Optional numbers and bools (`int?`, `float?`, `bool?`) are a pair: the value and
a `present` flag (ADR 0024, ADR 0041). Closures capture by value in a single
8-byte slot per variable (ADR 0028), so the pair did not fit and the checker
rejected capturing an optional scalar with `E0219` (ADR 0058).

This decision covers closure captures only; map values of optional scalars
follow in ADR 0074.

## Decision

A closure capture of an optional scalar is stored as **one reference to a boxed
pair**, the same `[value][flag]` box that already crosses a call boundary (ADR
0041 §5). `none` is stored as `null`, so it allocates nothing.

- The capture slot keeps its one-word layout. The box is a two-field object
  (`ObjNewClass`) and the closure's `refmask` marks the slot as a reference, so
  releasing the closure releases the box with no new object kind.
- At closure creation the pair is boxed once. The closure owns the box.
- The closure body loads the slot, checks for `null`, and unboxes the pair into
  the same value local and flag local that every other optional scalar uses.
  `??`, `!`, `== none`, printing and narrowing behave identically.
- No new runtime function or MIR instruction is needed: the existing
  `box_pair` / `unbox_pair` lowering is reused.

## Consequences

- A closure can capture `int?`, `float?` and `bool?`; `E0219` no longer fires
  for this position.
- Capture stays by value: changing the variable after the closure is created
  does not change the captured pair.
- A present optional scalar costs one small box per capture, shared by all
  calls to that closure. A captured `none` costs no allocation.
- Nested closures work without a special case: the inner closure captures the
  outer closure's decoded local pair.
- Maps of optional scalars are supported separately by ADR 0074.

## Alternatives

- **Keep rejecting captures (`E0219`).** No change, but closures could not read
  the optional values that already work as locals, parameters and list items.
- **Widen the closure object layout to two slots per optional capture.** Avoids
  the box, but changes the closure field layout, the refmask and every capture
  offset; rejected for a small, rare capture shape.
- **Store the pair in two adjacent closure fields.** The same layout cost as
  widening, with no clear benefit over the existing call-boundary box.
