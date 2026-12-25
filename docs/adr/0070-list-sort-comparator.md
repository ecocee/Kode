# 0070 — Custom comparator for `list.sort(cmp)`

Status: Accepted  
Date: 2026-12-26

## Context

`xs.sort()` sorts `[int]`, `[float]`, `[string]`, and `[bool]` in ascending natural order via runtime helpers (`kode_list_sort_int`, `kode_list_sort_float`, `kode_list_sort_str`, `kode_list_sort_bool`). Lists of classes, descending orders, and multi-key sorts had no built-in way to sort in place with a user-supplied comparator.

## Decision

Overload `xs.sort` when called with one argument `cmp: fn(T, T) -> int`:

- **Comparator contract:** `cmp(a, b) < 0` places `a` before `b`; `cmp(a, b) == 0` treats them as equal (preserving relative order); `cmp(a, b) > 0` places `b` before `a`.
- **Supported element types:** Any list element type `T`, including `[int]`, `[float]`, `[string]`, `[bool]`, `[Class]`, and optional scalar lists.
- **Lowering:** Lower `xs.sort(cmp)` inline in MIR (`crates/kode-mir/src/lower/data.rs`) as a stable in-place bottom-up merge sort using a scratch list and `Inst::CallIndirect`, rather than passing a C function pointer into `kode-rt`. This supports both plain functions and capturing closures without changing the runtime ABI or adding closure trampolines.
- **Diagnostics:** Invalid comparator arguments reuse `E0242` (`sort` needs a `fn(T, T) -> int`).

## Alternatives

- **Runtime `qsort_r` / callback ABI:** Requires wrapping Kode closures into C trampolines and thread-local context pointers per platform. Inline MIR lowering avoids platform-specific callback ABIs.
- **Return a new sorted list:** Breaks symmetry with `xs.sort()`, which sorts in place and returns `unit`.

## Consequences

- `xs.sort()` with zero arguments continues to call the fast-path runtime sorters.
- `xs.sort(cmp)` allocates one temporary scratch list when `xs.len() > 1` and releases it on exit, keeping reference counts balanced.

