# 0065 — List methods on packed and wide lists

Status: accepted. Date: 2026-12-21.

## Context

`[bool]` lists are packed (one byte per item) and `[int?]`, `[float?]`,
    `[bool?]` lists are wide (two `u64` slots per item). The list methods in
`kode_sema::std_fns` (`pop`, `clear`, `reverse`, `insert`, `remove_at`,
    `first`, `last`, and `contains`/`index_of`/`sort`) were written for the
normal eight-byte layout only. As a result:

- `[bool]` was rejected for every method except `len`, `add`, `map` and
    `filter` (`E0217`).
- `[int?]` methods miscompiled: `first`, `last` and `pop` hit the MIR
verifier (`retain on a non-reference value`), and `reverse`, `insert` and
    `remove_at` read or wrote one word per item instead of two.

## Decision

- Every list method now handles all three layouts.
- `[bool]` gets the same method set as `[int]`, `[float]` and `[string]`:
`sort`, `contains`, `index_of`, plus the generic `pop`, `clear`,
    `reverse`, `insert`, `remove_at`, `first` and `last`.
- `pop`, `first` and `last` on a wide list return the item as an optional
scalar. The runtime boxes the value/flag pair at the call boundary, the
same way an optional scalar function result is boxed (ADR 0041 §5), so MIR
decodes it with the existing pair machinery.
- `insert` on a wide list takes the item's value and flag separately; MIR
builds both from the argument, including `none` and a plain value widened
to `T?`.
- `clear`, `reverse`, `insert` and `remove_at` keep their item count and
throw semantics on every layout.
- `contains` and `index_of` compare bool items by truth value.

## Consequences

- `[bool]` programs can use the full list method set.
- `[int?]`, `[float?]` and `[bool?]` list methods return correct values and
no longer trip the verifier.
- Wide `pop`/`first`/`last` allocate one box per call; this matches the
existing optional-scalar call boundary.
- The spec table in `docs/reference/spec/13-stdlib.md` no longer excludes
`[bool]` from these methods.

## Alternatives

- Keep `[bool]` methods rejected and tell users to convert to `[int]`. Rejected:
packed bool lists are a first-class type and the inconsistency is a bug, not
a design.
- Add separate MIR lowering for each wide method instead of boxing the result.
Rejected for `pop`/`first`/`last`: it duplicates the empty-check and
ownership logic; boxing reuses the pair path already required for optional
scalars.
