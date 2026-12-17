# 0061 — Compile-time evaluation (`const fn`)

Status: accepted
Date: 2026-12-17.

## Context

Kode has `const` declarations, but they only accepted a literal or a negated
literal. The checker folded those forms in `collect_consts`, and every other
initialiser was E0307. There was no way to derive a constant, share a lookup
table or call a helper at compile time.

Checked integer arithmetic (ADR 0009) and the MIR-only backend (ADR 0010) are
already in place, so a small evaluator can run on the typed AST and hand MIR a
plain [`ConstVal`] without changing the runtime ABI.

## Decision

1. **Syntax.** A free function may be marked `const`:

   ```
   const fn double(x: int) -> int => x * 2

   const fn fact(n: int) -> int {
       if n <= 1 { return 1 }
       return n * fact(n - 1)
   }

   const ANSWER = double(21)
   ```

   `const fn` is an ordinary function at run time as well. Methods and generic
   const functions are rejected for now with E0426.

2. **Types.** Parameters and the return type must be `int`, `float`, `bool` or
   `string`. A const function must return a value; there is no unit-valued
   `const fn` in this slice. Classes, lists, maps, optionals, errors, tasks,
   channels, closures and functions are E0424.

3. **Allowed operations.** Literals, constants, parameters and local variables,
   unary `-`, `!`, `~`, binary arithmetic, comparisons, `and`/`or`, bit
   operators, string `+`, `if`, `while`, `return`, `break`, `continue`,
   assignment to a local, and calls to other `const fn`s. Everything else is
   E0424 at the declaration, including calls to ordinary functions, built-ins,
   methods and standard-library functions.

4. **Initialisers.** A `const` initialiser is evaluated by the same evaluator.
   Constants therefore accept arithmetic and `const fn` calls as well as plain
   literals. A non-constant expression is still E0307.

5. **Checked arithmetic.** Integer evaluation uses the same checked rules as
   the runtime: overflow is E0315 and division or remainder by zero is E0425.
   Shifts by a count outside 0..63 give 0, matching the native backends.

6. **Limits.** Evaluation has a step limit of 100,000 expression steps and a
   call-depth limit of 64. Exceeding either is E0425, never a compiler hang.

7. **No ABI change.** Evaluated values become ordinary MIR operands. Programs
   that do not use `const fn` produce the same code and binary size as before.

Diagnostics: **E0424** (operation not allowed in a const function), **E0425**
(const evaluation failed: step limit, depth limit or division by zero), and
**E0426** (a const function with type parameters).

## Consequences

- Derived constants work without runtime work, and the evaluator is small and
  deterministic.
- `const fn` is not a second type system: it reuses the normal checker for the
  body and the normal MIR lowering for runtime calls. Only the evaluator's
  subset is new.
- The self-hosted compiler does not parse `const fn` yet; existing programs and
  all existing oracles are unchanged.

## Alternatives rejected

- **Full compile-time evaluation of every function.** Too large and would make
  errors depend on evaluation order rather than the type system.
- **A separate const-only expression grammar.** It would duplicate the parser
  and the checker for no benefit.
- **Allowing I/O or allocation in `const fn`.** Evaluation must be pure and
  deterministic; file, network, time and environment access stay out.
