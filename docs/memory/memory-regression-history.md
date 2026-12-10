# Memory Regression History

## 2026-12-09 — field-mask boundary audit

- Reproduced 64-field and 65-field behavior.
- Added `E0237` semantic validation for classes and enum payload variants above 63 fields.
- Added end-to-end and runtime unit regressions.
- Added compile-fail coverage.

## Known baseline

- Strong cycles remain expected to leak until weak/cycle support is implemented.
- 63-field boundary tests remain passing.
- The existing atomic retain/release implementation is covered by concurrency unit tests, but a complete race proof remains unresolved.
