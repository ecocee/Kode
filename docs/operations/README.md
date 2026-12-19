# Operations

Building, testing and shipping Kode.

- [Releasing](releasing.md) — tags, artifacts, installers and checksums (entry page: [../RELEASING.md](../RELEASING.md)).
- [Versioning](../VERSIONING.md) — one source for version, ABI and compatibility contracts.
- [Sanitizers](../architecture/memory/sanitizers.md) — ASan, UBSan, TSan.
- [Fuzzing](../../fuzz/README.md) — cargo-fuzz targets, seeds and short smoke runs.
- [Status generation](../STATUS.md) — `scripts/status.sh` and `scripts/site_status.py`.

CI is defined in `.github/workflows/ci.yml`. The commands are in
[../../CONTRIBUTING.md](../../CONTRIBUTING.md).
