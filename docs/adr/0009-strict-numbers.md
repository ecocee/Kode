# ADR 0009: No implicit conversions between numbers
Status: accepted. The amendment in the second half of this file is **proposed and not accepted**; current behavior remains as described in the first section.

`int` and `float` never mix silently (E0210). Use `int(x)` and `float(x)`.
`int / int` is integer division. `+ - *` wrap on overflow for now; checked arithmetic is planned.

## Proposed amendment: checked arithmetic (not accepted)

This amendment is prepared for review under issue #61. It records the current
behavior, proposes a complete replacement for the "for now" sentence above, and
changes no compiler, runtime, specification, self-host or test behavior until it
is accepted. If accepted, its decisions replace the wrapping rule in this ADR and
the matching notes in the specification and roadmap.

### Current behavior (evidence for the change)

- `+`, `-`, `*` and unary `-` on `int` use two's-complement wraparound in
  `crates/kode-llvm/src/lower.rs`. Constant folding and the self-hosted
  interpreter follow the same wrapping rule.
- `int / int` truncates toward zero and `int % int` keeps the sign of the left
  operand. A constant zero divisor is `E0204`; a runtime zero divisor calls
  `kode_div_zero` (`crates/kode-rt/src/core/error.rs`), which prints a runtime
  error and exits with status 1. It is **not catchable** by `try`/`catch`
  (spec chapter 10).
- `INT_MIN / -1` wraps to `INT_MIN` and `INT_MIN % -1` gives `0` in the current
  backends. `-INT_MIN` wraps to `INT_MIN`.
- Shifts by a negative count or by 64 or more give `0` (ADR 0019). Bitwise
  operators and `float` IEEE behavior are unchanged by that ADR.
- `tests/run-pass/int_arith.kode` prints `INT_MAX + 1` as `INT_MIN`, and
  `tests/run-pass/int_min.kode` relies on `INT_MIN * -1` wrapping.
- ADR 0048 establishes that a recoverable invalid-value check can raise a
  catchable error, while the older index, key, division-by-zero and `!`
  failures still stop the program. The self-host parity oracle for the
  interpreter is `selfhost/eval.kode`; operator lowering is in
  `selfhost/lower_expr.kode` and `selfhost/ops.kode`.

### Proposed decisions

1. **Checked is the default.** `+`, `-`, `*`, unary `-` and the compound
   assignments `+=`, `-=`, `*=` on `int` perform signed 64-bit overflow checks.
   `INT_MIN` is `-9223372036854775808` and `INT_MAX` is
   `9223372036854775807`. A mathematical result outside that range is an
   overflow. The same rule applies to compile-time constant folding and to
   runtime values; there is no silent wraparound path left in `+ - *`.

2. **Overflow behavior.** A compile-time constant expression that overflows is a
   compile error. A runtime overflow stops the program with a runtime error
   that names the operation and line, for example
   `kode: runtime error: integer overflow in `+` at line N` and a help line that
   directs the caller to `wrapping_*` or `saturating_*`. The process exits with
   status 1, like `kode_div_zero` and `kode_list_oob`.

   The checked cases are:
   - `a + b`: overflow when the mathematical sum is outside the `int` range;
   - `a - b`: overflow when the mathematical difference is outside the range;
   - `a * b`: overflow when the mathematical product is outside the range;
   - `-a`: overflow when `a == INT_MIN`;
   - `a / b`: overflow when `a == INT_MIN` and `b == -1` (division by zero
     remains E0204 at compile time and the existing runtime failure at run
     time);
   - `a % b`: `INT_MIN % -1` is defined as `0` and is **not** an overflow;
   - `<=`, `<`, `>`, `>=`, `==`, `!=`, `&`, `|`, `^`, `~`, `<<` and `>>` keep
     their current behavior and do not report arithmetic overflow.
   `float` arithmetic keeps IEEE 754 behavior and is not checked by this ADR.

3. **Catchability: overflow is fatal, not catchable, in the first
   implementation.** It follows `kode_div_zero`, index and key errors and `!`
   rather than `throw`/ADR 0048: it ends the program with status 1 and cannot be
   caught. `try`/`catch` stays for explicit `throw`/`Error` values and the
   existing catchable builtins. This is deliberate: making operators catchable
   would require an error landing pad after every arithmetic operation and would
   also change what a division-by-zero failure means. `checked_*` builtins below
   are the recoverable form and can be used where input must be validated
   without terminating the process.

4. **Error code.** Reserve **`E0315`** for integer overflow. It is currently
   unused and already named as the planned checked-arithmetic code in
   `docs/reference/spec/07-planned.md`. Its documentation will say "integer
   overflow" and its failing test will cover the compile-time constant case.
   Runtime overflow uses the same identifier in documentation and tests, while
   its process output keeps the runtime-error wording used by
   `kode_div_zero`; it does not create a catchable `Error` object. `E0204`
   remains "division by zero" for both the constant divisor and the runtime
   zero-divisor failure.

5. **Explicit arithmetic operations.** Add free builtins with fixed names, no
   new syntax and no operator overloading:
   - wrapping: `wrapping_add(a: int, b: int) -> int`,
     `wrapping_sub(a: int, b: int) -> int`,
     `wrapping_mul(a: int, b: int) -> int`,
     `wrapping_neg(a: int) -> int`;
   - saturating: `saturating_add(a: int, b: int) -> int`,
     `saturating_sub(a: int, b: int) -> int`,
     `saturating_mul(a: int, b: int) -> int`,
     `saturating_neg(a: int) -> int`;
   - recoverable checked: `checked_add(a: int, b: int) -> int?`,
     `checked_sub(a: int, b: int) -> int?`,
     `checked_mul(a: int, b: int) -> int?`,
     `checked_neg(a: int) -> int?`, returning `none` on overflow and the exact
       mathematical value otherwise.

   Wrapping results are two's-complement modulo 2^64, matching today's `+ - *`
   results. Saturating results clamp to `INT_MIN` or `INT_MAX`. `checked_*`
   returns `none` rather than throwing, so it composes with `??` and narrowing.
   No explicit `wrapping_div`, `saturating_div` or `checked_div` is added in
   this amendment: the only non-zero division overflow is `INT_MIN / -1`, which
   is covered by the checked `/` rule and can be written as a guard or
   `checked_div` in a later additive change if needed. Compound assignments use
   the checked operator; users who need wrapping assignment write
   `x = wrapping_add(x, y)`.

6. **Compatibility impact.** This is a source and behavioral breaking change for
   existing programs and tests, so it must ship with a changelog entry and an
   explicit compatibility statement:
   - any program that relied on silent `+ - *` or unary `-` wraparound (hash
     functions, checksum code, ring-buffer arithmetic, deliberate overflow
     tests) changes from producing a value to a compile error or runtime stop;
     it must opt into `wrapping_*` (or `saturating_*` where clamping is meant);
   - constant expressions that currently wrap become `E0315` compile errors;
   - `INT_MIN / -1`, `-INT_MIN`, and `INT_MIN * -1` become overflow failures;
   - `tests/run-pass/int_arith.kode` and `tests/run-pass/int_min.kode` must be
     updated to use explicit wrapping operations for the deliberate-overflow
     lines, and new compile-fail/run-pass tests must pin every boundary in
     decision 2;
   - the runtime ABI does not change; no type width or syntax changes;
   - no edition mechanism exists today. If the project adds editions before
     implementing this amendment, the newer edition gets the checked default and
     the legacy edition keeps wrapping with a deprecation warning; if no edition
     exists, the checked default lands directly with the changelog and migration
     notes above. Self-host `eval` output and the Rust oracle must agree in
     either case.

7. **Required self-host parity changes.** The port must change in the same
   commit as the Rust compiler, or the self-host corpus and parity gates must
   explicitly mark the affected cases as blocked:
   - `selfhost/ops.kode` and `selfhost/lower_expr.kode`: map checked `+ - *` and
     unary `-` to checked MIR operations (or lowering through explicit helper
     calls), and keep the existing bit/shift table unchanged;
   - `selfhost/eval.kode`: perform overflow checks for `add`, `sub`, `mul`,
     `neg`, `div` and `rem` (including `INT_MIN / -1` and `INT_MIN % -1`) using
     comparisons and bit operations rather than relying on the host Kode
     implementation's own wrapping; implement `wrapping_*`, `saturating_*` and
     `checked_*` with the same boundary behavior and runtime failure output;
   - `selfhost/operands.kode`, `selfhost/builtins.kode`, `selfhost/stdlib.kode`
     and `selfhost/signatures.kode`: register the new builtins with their
     argument and result types, including the `int?` result of `checked_*`;
     keep `E0204`/`E0315` diagnostic text and `print`/`stderr` behavior in
     parity with the Rust checker;
   - `selfhost/sema.kode`/constant folding (and `selfhost/consts.kode` where
     applicable): constant arithmetic must use the checked rule and report
     `E0315` instead of wrapping;
   - the self-host fixtures and corpus in `selfhost/spec` must be updated for
     any deliberately wrapping case, and the six-oracle parity, MIR and run
     gates must stay green.

8. **Acceptance evidence required before this amendment is applied.** Add
   compile-fail cases for constant overflow (`E0315`), run-pass and runtime
   failure cases for every boundary (`INT_MAX + 1`, `INT_MIN - 1`,
   `INT_MAX * 2`, `INT_MIN * -1`, `-INT_MIN`, `INT_MIN / -1`), a run-pass case
   proving `INT_MIN % -1 == 0`, wrapping/saturating/checked tests at both
   boundaries, and tests that catch does not intercept a runtime overflow.
   Add a self-host parity case for each boundary and an arithmetic benchmark
   before/after in `benchmarks/report.md` with a budget of at most 20% slowdown
   on arithmetic loops (or an optimization that recovers it). Until those tests
   and the implementation pass locally and the maintainer accepts this
   amendment, the current wrapping behavior and ADR status remain in force.
