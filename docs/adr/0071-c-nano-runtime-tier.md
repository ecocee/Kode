# 0071 — C11 Tier-0 Nano Runtime (`libkode_rt_nano.a`)

Status: Accepted  
Date: 2026-12-27

## Context

Every compiled Kode binary currently links `libkode_rt_core.a` (and `libkode_rt_net.a` when networking is used). Even after ADR 0068 split networking out, `libkode_rt_core.a` is a Rust `staticlib` compiled against Rust's `std`, which pulls ~350–480 KB of `std` machinery (unwinding, `core::fmt`, `std::io`, backtrace) into every program. On macOS arm64 (`0.3.17`), `hello.kode --release` (stripped) is `520,768` bytes (~509 KB), compared to `341,544` bytes for Rust and `33,432` bytes for C.

Per `AGENTS.md` Rule 11 (`.kode` → C → Rust) and Issue #155, we want minimal and compute-bound Kode binaries to link **≤ 50 KB** stripped without changing language semantics or `LAYOUT_TAG` (`abi=0006/layout=3`).

## Decision

Introduce a **3-tier runtime archive model** where Tier 0 is written in strict C11:

1. **Tier 0 (`rt/nano/rt_nano.c` → `libkode_rt_nano.a`):**
   - Pure C11 with zero Rust `std` dependency, compiled with `-std=c11 -O3 -ffunction-sections -fdata-sections -fno-asynchronous-unwind-tables -Wall -Wextra -Werror`.
   - Exports `kode_rt_abi_0006`, `KODE_RT_LAYOUT`, `kode_rt_init`, `kode_rt_finish` (honoring `KODE_LEAK_CHECK=1`), atomic `kode_retain`/`kode_release` for static & heap `STR` objects, console `print`/`stderr` helpers, checked integer arithmetic traps/helpers, and basic string helpers (`kode_str_concat`, `kode_int_to_str`, `kode_bool_to_str`, `kode_str_len`, `kode_str_eq`).
2. **Tiered Linking in `crates/kode-cli/src/compile.rs`:**
   - When `KODE_SANITIZE` and `KODE_RT_LIB` are unset on the host target, `link_runtime` attempts linking in order:
     1. `[libkode_rt_nano.a]`
     2. `[libkode_rt_core.a]`
     3. `[libkode_rt_net.a, libkode_rt_core.a]`
   - Any program referencing symbols outside Tier 0 (`list`, `map`, `class`, `json`, `fs`, `http`, `pg`, `spawn`) naturally falls back to Tier 1 or Tier 2.

## Alternatives

- **Make `crates/kode-rt` `#![no_std]`:** Requires rewriting or gating `std` across 20+ Rust modules and conflicts with Rule 11 (prefer C over Rust for low-level runtime boundaries).
- **Inline everything in `kode-llvm`:** Duplicates formatting, overflow, and leak-check logic in LLVM IR and loses C11 maintainability.

## Consequences

- Minimal and scalar/string programs (`hello.kode`, `fib.kode`, `const_fn.kode`) link against `libkode_rt_nano.a` with **zero Rust `std`**, targeting **≤ 50 KB** stripped.
- Future phases can incrementally expand `rt/nano/` (lists, arenas, ThinLTO) without breaking Tier 1/Tier 2 fallback.

