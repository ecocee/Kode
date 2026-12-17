# 0064 — WebAssembly (wasm32-wasi) target

Status: accepted
Date: 2026-12-17.

## Context

Issue #68 asks for a WebAssembly target: a minimal program must build and run,
and unsupported features must fail with a clear diagnostic. Kode already emits
LLVM IR for every target in `crates/kode-target`; wasm needs a target row, a
small runtime, and a linker path. The native runtime archive and its libc/syscall
dependencies cannot be linked into a WASI module, and the managed `kode-codegen`
backend only covers Mach-O, ELF and COFF.

## Decision

Add a `wasm32-wasi` target (`wasm32-unknown-wasi` triple, 32-bit pointers,
little-endian, WASI preview 1):

- **Target row** in `crates/kode-target`: `ExeFormat::Wasm`, data layout
  `e-m:e-p:32:32-p10:8:8-p20:8:8-i64:64-n32:64-S128`. The 32-bit refusal is
  waived for this row only; wasm uses the embedded shim, not a runtime pack.
- **Runtime shim** in `tools/wasm/runtime.c`: a tiny C file compiled with
  `clang --target=wasm32-unknown-wasi -O2 -c`, calling WASI `fd_write` and
  `proc_exit`. It prints strings (static string header: length at offset 16,
  bytes at 24), `int`, `bool` and separators, implements checked `int`
  arithmetic and no-op retain/release, and exports `_start` calling `main()`.
- **Linker path** in `crates/kode-link/src/wasm.rs`: compile the shim and link
  the IR object with `wasm-ld` (on `PATH`) or `rust-lld -flavor wasm` (from a
  rustup toolchain). Overrides: `KODE_WASM_CC`/`KODE_CLANG` and `KODE_WASM_LD`.
  Flags: `--no-entry --export=_start --export-memory`.
- **Diagnostics**: the LLVM emitter rejects runtime calls outside the supported
  surface with `` `kode_...` is not available in the wasm32-wasi target yet``.
  Allowed calls are `PrintStr`, `PrintInt`, `PrintBool`, `PrintNl`, `PrintSep`
  and `Exit`; user functions and scalar integer arithmetic are allowed.
  Lists, maps, classes, floats printing, strings methods, file/network I/O and
  C FFI are refused before linking.
- **Build/run**: `kode build --target wasm32-wasi prog.kode -o prog.wasm`
  produces a WASI command module. `kode run` does not execute wasm directly; run
  the file with Node (`node --experimental-wasi-unstable-preview1` using
  `node:wasi`) or another WASI preview 1 runtime.
- Native ABI 0006 and runtime layout are unchanged. The managed `kode-codegen`
  backend does not emit wasm yet; a source checkout with `clang` and a wasm
  linker is required.

## Consequences

- Verified locally: `print("hello wasm")` builds to an 817-byte module and
  prints `hello wasm` under Node 24 WASI; `print(1 + 2)` prints `3`.
- Unsupported programs fail at code generation with the runtime symbol name,
  e.g. a list program reports `` `kode_list_new` is not available ...``.
- Integration tests in `crates/kode-cli/tests/wasm.rs` cover target listing,
  minimal build/run (skipped when `clang`, a wasm linker or Node is absent) and
  the unsupported-runtime diagnostic.
- Alternatives rejected: linking the native `libkode_rt.a` (not available for
  wasm32 and depends on libc/syscalls); doing nothing (issue #68); using a
  JavaScript/embedding host (keeps the toolchain self-contained on the standard
  LLVM wasm backend). A fuller runtime (collections, strings, formatting) is a
  follow-up, not part of this slice.
