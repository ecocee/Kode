# Memory Test Suite

## Quick checks

```bash
KODE_LEAK_CHECK=1 cargo test -p kode-rt -p kode-mir
cargo test -p kode-cli --test memory_safety
cargo test -p kode-cli --test conformance compile_fail
./benchmarks/leaks/run.sh
python3 benchmarks/memory/run.py
```

## Coverage

- Runtime retain/release, nested objects, maps, lists and field masks.
- End-to-end classes, collections, closures, channels and early returns.
- Strong-cycle leak baselines.
- Classes and enum payloads beyond 64 slots are supported via scalable reference masks (ADR 0050).
- Allocation-heavy RSS and wall-time benchmarks.

The leak suite is intentionally non-random and uses exact live-object counts, not RSS alone.
