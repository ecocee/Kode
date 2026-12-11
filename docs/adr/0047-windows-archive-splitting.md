# ADR 0047 — Runtime archive splitting on COFF and static linking on Windows

## Status

Accepted (2026-12-07).

## Context

A hello world on macOS links to ~302 KB stripped, while the same program on
Windows measured ~6.86 MB. Two causes:

1. Windows builds link fully statically (`-static` in `platform_args`), baking
   the MinGW C runtime and libgcc into every binary.
2. `build.rs` did not split the runtime archive on Windows: `core` held the
   whole `kode-rt` archive, so network objects could be pulled into programs
   that never use the network. On macOS/Linux the split keeps them in `net`,
   which is only linked when a smaller core-only link fails.

## Decision

- Attempt the same `core`/`net` split on COFF in `build.rs`, using the LLVM
  tools (`llvm-ar`/`llvm-nm`) that ship with the Clang install Kode already
  requires on Windows, with MinGW's `ar`/`nm` as a fallback. If no tool is
  available or the split fails, fall back to embedding the whole archive (correct,
  only larger), exactly as before.
- Keep fully static linking on Windows. The single `.exe` with no runtime DLL
  dependency is the documented distribution promise; dynamic linking is not
  supported and `KODE_CC` only changes the linker driver.
- Document expected sizes in `docs/reference/windows.md`.

## Consequences

- No Windows host is available in this repository's CI to measure the effect;
  the split's success and any size reduction must be confirmed on a Windows
  machine. The fallback guarantees builds never break because of a bad split.
- If the split succeeds, hello world on Windows should drop toward the macOS
  floor; network programs keep paying for TLS/HTTP/PostgreSQL as before.
- `docs/audits/repository-audit.md` A8 (runtime coupling) remains accurate until the
  runtime itself is split into separate crates.