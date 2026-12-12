# 48. `chr` raises instead of returning U+FFFD

- Status: accepted, and implemented
- Date: 2026-12-08

## Context

`chr(n)` turns a code point into a one-character string. For a value that is
not a Unicode scalar value — negative, past `0x10FFFF`, or a surrogate — it
returned U+FFFD, the replacement character:

```
print(chr(-1))          # printed the replacement character
print(chr(1114112))     # printed it again
```

Nothing in that output says the value was rejected, so `chr` disagreed with
every other indexing builtin: `s.char_at(i)`, `s.slice(a, b)` and `bytes.set`
raise a catchable error for an out-of-range position. The spec table in
`docs/reference/spec/13-stdlib.md` already stated that `chr` "raises an error unless
`0 <= n <= 1114111` and `n` is not a surrogate", so the compiler and its own
documentation disagreed. The replacement character also silently corrupts text
a program goes on to write to a file or send to a server: U+FFFD is a legal
character that no later step can tell from a real one.

The second half of the defect was structural. The runtime side is `kode_chr` in
`crates/kode-rt/src/std_fns.rs`; the type checker learns that a builtin may
raise from the `throws` flag of its row in `crates/kode-sema/src/std_fns.rs`.
The row for `chr` did not set it, so once `kode_chr` did throw, the call site
had no error landing pad and the throw crossed into a freed frame: the probe
exited 139 (SIGSEGV) instead of reporting.

## Decision

`chr(n)` raises a catchable error and the row says so: `throws: true`, which is
what `char_at`, `slice`, `to_int` and the rest of the throwing family already
carry. The message names the value, `chr(-1) is not a Unicode scalar value`,
because the argument is a number the caller computed and a generic "invalid
argument" would send them looking at the wrong place.

This is recorded as an ADR because it changes what an existing program does,
but it is a **bug fix, not a language change**: the checked behavior is the
behavior the specification already described, and it is the behavior every
comparable builtin has. No syntax, type or name moves, so the compiler version
requirement does not move and no program needs an edit to keep compiling — a
program that wanted the replacement character can write `chr(0xFFFD)`.

## Alternatives

- **Keep returning U+FFFD.** Rejected: indistinguishable from a valid answer,
  and it contradicts the spec and the rest of the slicing family.
- **Return an `Option`: `chr(n)` gives `str?`.** Rejected: every call site would
  unwrap a value it already validated, or an invalid call would become a silent
  `None` — the same hiding with more typing. It also breaks every existing
  `chr` call, which the bug fix does not.
- **Panic (an uncatchable abort).** Rejected: a program validating user input
  (`chr(parse_int(s))`) must be able to recover, as it can from `char_at`.
- **Clamp to U+10FFFF or 0.** Rejected: produces text the program never asked
  for, which is what the replacement character already did.

## Consequences

- `chr(-1)`, `chr(1114112)` and `chr(0xD800)` are catchable errors whose message
  contains the argument; the call returns nothing on the error path.
- The `throws` flag is part of the builtin table, not of user code, so no
  existing program loses a type check. `selfhost/stdlib.kode`, which mirrors
  signatures only, needs no change for the flag.
- A program that relied on the replacement character is broken by a patch
  release. That is the point of the changelog entry, and the reason this ADR
  exists even though no grammar moved.
- The segfault path is gone, and it is gone only because the runtime function
  and the row moved together: a throwing builtin without `throws: true` is a
  crash, so any new throwing builtin gets the flag in the same commit.

## Evidence

- `tests/run-pass/chr_invalid.kode` prints `chr(1114112)` and `chr(-1)` inside
  `catch`, then two valid scalars, and its `.out` is:

  ```
  chr(1114112) is not a Unicode scalar value
  chr(-1) is not a Unicode scalar value
  A
  😀
  ```

- `crates/kode-rt/src/std_fns.rs` (`kode_chr`) throws
  `chr({n}) is not a Unicode scalar value`; `crates/kode-sema/src/std_fns.rs`
  carries `throws: true` for the row.
- `docs/reference/spec/13-stdlib.md` states the rule, and the `CHANGELOG.md` "Unreleased"
  entry records the fix and refers to this ADR.
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test
  --workspace`, `cargo test -p kode-cli --test llvm_conformance` and
  `kode fmt tests/run-pass examples --check` were green for commit `ecb1113`,
  which includes this change.
