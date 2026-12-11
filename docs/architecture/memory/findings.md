# Memory Safety Findings

## Confirmed

- Strong two-object cycles leak two objects; 10,000-object rings leak 10,000 objects.
- The previous 64-field representation could leave a field 63 reference leak; 65 fields could abort MIR lowering because `i64` was shifted beyond its range.
- Classes and enum payload variants are no longer capped at 63 fields; the reference mask is a bitset (ADR 0050).

## Reproduced baseline

`./benchmarks/leaks/run.sh` reports:

- `nocycle.kode`: exit 0, 0 leaks.
- `cycle.kode`: exit 3, 2 leaks.
- `ring.kode`: exit 3, 10,000 leaks.

## Unresolved

- Weak references and strong-cycle collection remain unimplemented.
- A concurrent retain-vs-last-release lifetime proof requires sanitizer and stress coverage before it can be declared safe or unsafe.
- No ASan, TSan or UBSan run is recorded yet.
