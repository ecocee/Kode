# Incremental Compilation Benchmarks

- `run.py` — Cold, warm, and 1-body-edit benchmark for `kode check`, `kode build`, and `kode test` on a 120-module (2,520-function) project.
- `scale_4m_gen.kode` — Pure Kode generator for a **4,022,206-line** (`200` modules × `100` functions, `kode.toml`) stress project.

## Generate & Run the 4M-Line Project

```sh
kode run benchmarks/incremental/scale_4m_gen.kode -- benchmarks/incremental/project_4m
kode check benchmarks/incremental/project_4m/src/main.kode
```

*(Note: `benchmarks/incremental/project_4m/` is gitignored so the repository stays fast to clone while the full 4M-line source tree can be generated locally in ~1 second.)*

