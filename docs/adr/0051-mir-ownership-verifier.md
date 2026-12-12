# ADR 0051 — MIR ownership verifier (PR-03)

Status: Accepted

## Context

`crates/kode-mir/src/verify.rs` only checked structural MIR correctness. Lowering
bugs in retain/release could reach LLVM and cause memory errors. The production
readiness tracker (PR-03) asked for a verifier that checks ownership states,
valid retain/release operations, use-after-release, and consistency between MIR
runtime calls and the runtime ABI contract.

## Decision

Extend `kode_mir::verify::verify` with:

1. Structural checks (unchanged).
2. Runtime ABI contract checks for `Callee::Rt` and `Callee::Std`: argument
   count and result presence must match the runtime signature. `RtFn::arity`
   and `RtFn::returns` provide the contract table in `kode-mir/src/ir.rs`.
3. Ownership-state tracking across basic blocks using a worklist dataflow
   analysis:
   - State per reference local: `Live`, `Released`, or `Indeterminate`.
   - State propagates through `Goto`, `Branch`, and loops until a fixpoint.
   - At a join, a `Live` vs `Released` conflict becomes `Indeterminate`
     instead of being silently accepted.
   - `Retain`/`Release` operands must be reference (`Ref`) values; scalars are
     rejected.
   - A local released twice is rejected (including across paths).
   - A local used after release is rejected.
   - Retaining a released or indeterminate local is rejected.
   - Reassignment via `Assign`, `Call` result, or `Load` clears the released
     state (sets `Live`).
   - Unreachable blocks are checked with a conservative all-`Live` entry.
4. Function-exit validation: a direct `Return` of a released or indeterminate
   local is rejected; locals released on one path and live on another become
   `Indeterminate` and any later use is reported.

The verifier runs in `kode-cli` (build/run/test) and `kode-llvm::front` before
code generation, as before. It does not change language semantics or MIR output.

The ABI contract is checked in two places:
- `kode-mir` owns `RtFn::arity` / `RtFn::returns` (the authoritative table).
- `kode-llvm` keeps the C symbol names and type strings in `rt_entry`; a unit
  test (`rt_contract_tests`) verifies every `RtFn` variant is present and that
  arity and result presence agree with the MIR contract.

## Consequences

- Lowering bugs that produce invalid retain/release, use-after-release across
  blocks, or mismatched runtime calls now fail before LLVM with a clear
  diagnostic.
- Conflicting ownership states at joins are not silently accepted: they become
  `Indeterminate`, and any later use/retain/release of that local is reported.
- All existing valid programs still pass; checks are conservative and fail
  closed when a state cannot be verified safely.
- Full refcount balance at function exit, use-after-move, and interprocedural
  analysis remain future work (see limitations below).

## Limitations

- The verifier does not prove that every owned reference is released exactly
  once at function exit; it relies on lowering's exit block for the final
  release. It detects double release and use-after-release on each path.
- Ownership obligations for borrowed vs. owned locals are not distinguished;
  any `Release` on a live local is allowed and tracked.
- Indeterminate locals disable further checking for that local rather than
  aborting the whole function, to avoid false positives on benign merges.
- The ABI contract still has two tables (MIR + LLVM type strings); only
  arity and result presence are checked for agreement. Symbol names and C types
  remain LLVM-side.

## Alternatives considered

- Full interprocedural ownership proof: rejected for this milestone as too large
  and risky; the goal is a gate that catches seeded defects, not a new model.