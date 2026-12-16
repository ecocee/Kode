# ADR 0050: object layout v2 — scalable reference mask

Status: **accepted** — classes and enum payloads with more than 64 slots are now
supported; E0237 is retired for both.

## Context

Object layout v1 stored the reference mask and weak mask as single `i64` words,
which capped classes and enum payload variants at 63 fields (E0237). The cap was
a latent correctness issue: optional scalar fields take two slots, so a class with
32 optional scalars already reached 64 slots. The WEAK flag (`1 << 22`) also
overlapped the `nfields` field extracted from `kind >> 16`, which masked the
overflow in the old `min(63)` loops.

## Decision

1. **Extra mask words.** For objects with more than 64 slots, additional 64-bit
   reference and weak mask words are stored immediately after the weak count
   (offset 40), reference words first. The field data starts at
   `40 + 16 * (words - 1)`, where `words = ceil(slots / 64)`. Objects with up to
   64 slots keep the 40-byte base layout byte-for-byte.
2. **Slot-indexed masks.** Masks are bitsets indexed by slot, not field. Lowering
   computes `ref_words`/`weak_words` arrays and stores word 0 inline (offsets 16/24)
   and words 1.. as extra stores after allocation. The runtime reads them via
   `mask_word(p, first_offset, extra_offset, w)`.
3. **Retire E0237.** The semantic check no longer rejects classes or enum payloads
   above 63 fields; `MAX_OBJECT_FIELDS` is removed.
4. **Fix WEAK overlap.** `WEAK` moves from `1 << 22` to `1 << 32`, and `nfields`
   extraction masks with `0xFFFF`, so the two no longer overlap.
5. **Runtime sizes.** `alloc_object`/`free_object` use `class_base(nfields)`,
   matching the compiler's `payload_base(slots)`. `kode_weak_drop` uses the same.

## Consequences

- Classes and enum payloads may have up to 65535 slots.
- Old archives (layout tag < 3) are refused by the ABI check.
- Layout tag becomes `layout=3` with `mask=bitset64/ext=16`.
- Closure objects and `spawn` argument blocks with more than 64 slots use the
  same scalable layout (stabilization milestone 1.3). The LLVM indirect-call
  path derives the code-pointer offset from the object header instead of using
  the fixed 40-byte base, so existing 64-slot objects keep their layout.
