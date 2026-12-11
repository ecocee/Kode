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
3. Ownership-state tracking per basic block:
   - `Retain`/`Release` operands must be reference (`Ref`) values; scalars are
     rejected.
   - A local released twice in one block is rejected.
   - A local used after release in the same block (without reassignment) is
     rejected. Reassignment via `Assign`, `Call` result or `Load` clears the
     released state.
   - Retaining a released local is rejected.

The verifier runs in `kode-cli` (build/run/test) and `kode-llvm::front` before
code generation, as before. It does not change language semantics or MIR output.

## Consequences

- Lowering bugs that produce invalid retain/release or mismatched runtime calls
  now fail before LLVM with a clear diagnostic.
- All existing valid programs still pass; the checks are conservative and
  per-block to avoid false positives across control flow.
- The verifier does not yet do cross-block dataflow, refcount balance at
  function exit, or full use-after-move analysis; those remain future work.

## Alternatives considered

- Full interprocedural ownership proof: rejected for this milestone as too large
  and risky; the goal is a gate that catches seeded defects, not a new model.