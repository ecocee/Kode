# 46. One target description, read by the emitter and the linker

- Status: accepted, and implemented
- Date: 2026-11-28
- Work packet: Phase 3

## Context

The backend asked the host what to do, in three ways that disagreed with each
other.

`kode-llvm` wrote a fixed data layout into every module:

```
target datalayout = "e-m:o-p270:32:32-…-f80:128-n8:16:32:64-S128"
```

That is the **x86_64** Mach-O layout. On an arm64 Mac it was simply wrong — no
`n32:64`, no `Fn32` — and the module said nothing about a triple, so clang chose
the host's. The mismatch was then hidden with `-Wno-override-module`, which
suppressed the one warning that would have said so.

`clang.rs` and `link.rs` each branched on `cfg!(target_os)` to pick flags: which
`-target` to pass, whether `-fPIC` is legal, which system libraries to name. A
`cfg!` is a fact about the machine running the compiler, so those branches could
never describe a different machine, and there was no name for one either: `kode
build --target …` did not exist.

## Decision

`crates/kode-target` holds one type, `TargetSpec`, and one table. The fields are
the facts that were scattered: triple, data layout, pointer width, endianness,
executable format, libc, minimum OS version, CPU, linker system libraries, and
the runtime archive.

- **One place inspects the host**: `TargetSpec::host()`. Everything downstream
  takes a `&TargetSpec`. `emit`, `compile_ir_with` and `link` remain as host
  wrappers over `emit_for`, `compile_ir_for` and `link_for`, so a caller that has
  no target in mind reads exactly as before.
- **The layouts are clang's own.** Each row was taken from
  `clang -target <triple> -S -emit-llvm -x c /dev/null` on this machine rather
  than written from memory, and `-Wno-override-module` is gone: the module now
  agrees with the backend, so there is nothing to suppress.
- **An unsupported target is refused, not approximated.** `TargetSpec::check()`
  rejects a 32-bit target (the emitted IR indexes runtime headers with `i64 16`,
  `i64 24`, `i64 32`, which assume 8-byte fields) and rejects any target with no
  runtime archive, naming the one that exists. `kode build --target linux-x86_64`
  fails before writing IR.
- **The runtime layout is a compiler input.** `LIST_LEN_OFFSET`,
  `LIST_CAP_OFFSET`, `LIST_DATA_OFFSET` and `LIST_LAYOUT_REV` live beside
  `RUNTIME_ABI` in this crate. The emitter's inlined offsets and `kode doctor`'s
  report read the same constants, so a change to the runtime's list header cannot
  quietly disagree with the code that indexes it.

## Consequences

The IR for a native build changed: it now names `arm64-apple-macosx11.0.0` and
the arm64 layout instead of claiming an x86_64 one. Measured on Darwin arm64 with
Apple clang 21.0.0, hello world went from 404,040 to 404,048 bytes — the triple
string, and nothing else.

A native LLVM toolchain now exists and is measured but not shipped. Phase 4 built
LLVM 21.1.0 and LLD from source (no Clang, no tools, X86+AArch64), wrote a 52 KB
C code generator (`kode-codegen`), and packaged all four runtime packs into a
verified installed SDK at `/tmp/packs_test_out` (127,406,748 B on disk and
25,932,840 B compressed (`tar.xz`); its `VERSION` file records `llvm 21.1.0`,
`lld 21.1.0` and the pinned LLVM sha256, and its `SHA256SUMS` lists per-file
checksums). `kode doctor` on that SDK with an empty environment reports bundled
`kode-codegen` 21.1.0 and `ld64.lld` 21.1.0 and exits 0; through it the
conformance suite is 248/248, 37 suites, 0 failures. The macOS SDK's stubs are
newer than LLVM 21 (they list `arm64e.x1-macos`), so the linker reads a filtered
copy of the SDK's `.tbd` stubs through `-syslibroot` and passes no
`-undefined dynamic_lookup`; the machine still needs its own SDK or CLT. A native-only install is 78.3 MiB
installed and 18.9 MiB compressed; the all-packs compressed installer is 24.73 MiB.
Stable doc: `docs/guides/toolchain.md`.

Cross-compiling is still not available: only `macos-aarch64` carries a runtime
archive, and every other row is refused with a message that says so. Adding one
is a new archive plus a row, not a new code path.

An unlisted host keeps working through a spec with an empty triple, which leaves
the two module header lines out and lets the backend answer for them as it did
before this ADR.
