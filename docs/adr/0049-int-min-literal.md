# 49. `int`'s minimum is a literal

- Status: accepted, and implemented
- Date: 2026-12-08

## Context

`int` is a 64-bit signed integer, so its smallest value is
`-9223372036854775808` (`i64::MIN`) and its largest is `9223372036854775807`.
The lexer read an integer literal as a positive magnitude and the parser put
the unary `-` on top, so the minimum had no spelling:

```
x = -9223372036854775808     # E0005: this integer is too large
```

The digits are 2^63, one past `i64::MAX`, so the lexer rejected them before the
parser ever saw the minus. The same held for every base (`-0x8000000000000000`,
`-0b1` followed by 63 zeros, `-0o1000000000000000000000`). Programs that needed
the minimum had to write `-9223372036854775807 - 1`, which is a subtraction, not
a constant, and `tests/run-pass/int_arith.out` only produced the value by
overflow.

The self-hosted port has the mirror problem and one more: its lexer validated
the digits of a decimal literal but not a base-prefixed one, so it wrapped
`0xFFFFFFFFFFFFFFFF` to `-1` where the oracle reports `E0005`, and `tests/
compile-fail/int_base_too_large.kode` diverged there.

## Decision

An integer whose magnitude is exactly 2^63 lexes as its own token, `IntMin`, in
every base. The parser folds a `-` **directly before** that token into a single
`Int(i64::MIN)` node whose span covers both tokens; the token in any other
position is `E0005`, with a help that names the one spelling that works.

`IntMin` does not become a distinct name in `kode tokens`: it reports `Int`.
That dump is the self-hosting oracle, and the port's tokens carry source text
rather than values, so 2^63 is an ordinary integer literal there. The port
mirrors the rule instead: `numbers.kode` keeps the magnitude as a literal and
validates base-prefixed digits against 2^63, `literals.kode` knows the minimum's
magnitude and gives `parse_int` a sign, and `expr.kode` folds the same pair.

## Alternatives

- **Let the lexer swallow the `-` into the literal.** Rejected: the lexer cannot
  tell unary minus from subtraction, so `a - 9223372036854775808` would quietly
  become `a` followed by a literal, and the tokens for `--9223372036854775808`
  would depend on how many minuses the lexer chose to consume.
- **Store integer literals as `u64`.** Rejected: one value would change the AST,
  MIR operand and const types for every consumer of a literal.
- **Saturate the literal to `i64::MAX`.** Rejected: a program that wrote the
  minimum would get a different number with no error, which is the failure mode
  the checked builtins exist to avoid.
- **Accept 2^63 anywhere and wrap.** Rejected: a bare `9223372036854775808` would
  become `-9223372036854775808`, which is not what its digits say.
- **Arbitrary-precision literals.** A type feature, not a spelling fix.

## Consequences

- `-9223372036854775808` is one `Int` node, so `kode ast` shows one literal and
  `kode fmt` prints it back unchanged. Whitespace is not token-level, so
  `- 9223372036854775808` folds the same way.
- `--9223372036854775808` stays a negation of the minimum and wraps to the
  minimum, like every other `int` negation (ADR 0009's wrapping rule); constant
  folding already used `wrapping_neg`.
- The base spellings work too: `-0x8000000000000000`, the 2^63 binary form, and
  the octal form. A bare 2^63 in any base is `E0005`, and its help now names the
  negated spelling.
- The minimum is a literal, not a new type: `int` still cannot hold 2^63, and
  `u64` still does not exist.
- The port's base-literal check is now the oracle's: an oversized `0x` / `0b` /
  `0o` literal is `E0005` instead of a wrapped value, so `tests/compile-fail`
  agrees again.
- The token stream for `-9223372036854775808` is `Minus`, `Int`, exactly what a
  text-based lexer produces, so `kode tokens` and the port's dump stay equal.

## Evidence

- `tests/run-pass/int_min.kode` (+ `.out`) writes the minimum, adds one, halves
  it, multiplies by `-1`, and compares `-0x8000000000000000` with it.
- `tests/compile-fail/int_min_bare.kode` (+ `.err`) pins `E0005` for a bare
  2^63.
- `docs/reference/spec/01-lexical.md` states the rule; `CHANGELOG.md` "Unreleased" records
  it and refers to this ADR.
- `cargo test --workspace` (including `llvm_conformance`), `cargo clippy
  --workspace --all-targets -- -D warnings` and `kode fmt --check` pass, and
  `./scripts/selfhost.sh all` is green, including the corpus gate over the new
  program (7/7 in scope, 54 programs recorded out of scope).
