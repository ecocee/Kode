# Memory Performance Baseline

Run:

```bash
python3 benchmarks/memory/run.py
```

The script measures wall time and peak RSS for small objects, nested collections and repeated string allocation. It requires `target/debug/kode` and reports the machine and compiler version.

No performance claim is made until the script is run and the JSON and machine context are committed in reproducible benchmark evidence.

## Measured baseline

Machine: Darwin 27.2.0 / arm64. Compiler: `kode 0.3.12`. Builds: debug workspace compiler and `kode build` defaults. Leak checking: enabled. Final run: 2026-12-09.

| workload | wall ms | peak RSS | exit |
|---|---:|---:|---:|
| 100,000 small objects | 357.411 | 1776 KB | 0 |
| 5,000 nested collections | 430.091 | 2240 KB | 0 |
| 100,000 strings | 478.413 | 1824 KB | 0 |

These are one-machine baseline measurements, not cross-platform or release-profile claims.
