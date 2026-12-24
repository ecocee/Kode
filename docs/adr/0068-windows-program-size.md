# 0068 — Windows program size: a core-only runtime build, function sections and LLD

Status: proposed
Date: 2026-12-23.

## Context

Hello world on Windows was 6,778,336 bytes, or 2,070,016 with `--release`,
against about 302 KB on macOS. Three things kept unused code in the program:

1. **The `core`/`net` split did not work.** `build.rs` splits the runtime archive
   by object, but link-time optimization leaves the whole runtime in one object
   that calls into TLS. ELF and Mach-O links tolerate that. A PE link reports
   undefined symbols before it drops unused sections, so linking `core` alone
   always failed and every program fell back to the whole runtime.
2. **One section per object.** Rust turns function sections off for
   `x86_64-pc-windows-gnu`, so the linker could only keep or drop the runtime as
   a whole.
3. **GNU ld keeps unwind data.** Its PE script has `KEEP(*(.pdata*))`. That data
   refers to every function, so `--gc-sections` removes almost nothing even when
   functions have their own sections.

## Decision

On `*-windows-gnu`, and nowhere else:

- `kode-rt` gets a `net` feature, on by default, that holds HTTP, TLS and
  PostgreSQL. `build.rs` builds the runtime twice: without `net` for `core`, and
  whole for `net`. The link order is unchanged: `core` first, then both.
- Both builds pass `-Zfunction-sections=yes`. The flag is unstable, so that one
  `cargo rustc` run gets `RUSTC_BOOTSTRAP=1`, and the flag reaches only the
  `kode-rt` crate. If the compiler refuses it, the build warns and continues
  without it.
- Links use LLD (`-fuse-ld=lld`) when `ld.lld.exe` is beside clang or on `PATH`.
  It is part of the LLVM package Kode already needs. Without it GCC uses GNU ld.
- The runtime defines `_fltused`. Objects from clang's MSVC target refer to it; GNU
  ld supplies it silently and LLD does not, so C libraries for `extern fn` built
  that way would stop linking.
- Programs built without `-g` drop DWARF in the link. It came from Rust's own
  libraries. Symbol names stay in a build without `--release`.
- A release build of Kode takes the DWARF out of the embedded archives with
  `llvm-objcopy`.

## Alternatives

- **The core-only build alone**, with no unstable flag and GNU ld: 559,104 bytes.
  This is the fallback if the flag or LLD is not acceptable.
- **Function sections alone**: 2,067,968 bytes with GNU ld, 742,400 with LLD. The
  TLS library's assembly and tables stay in.
- **More codegen units instead of function sections**: 555,008 bytes.
- **Batching the object names given to `ar`**, so the split also runs in a debug
  build: no size change, and slower links.
- **Dynamic linking**: breaks the single-file promise.

## Consequences

Measured on Windows 11 (build 26300) with Rust 1.100.1, clang 23.1.7 and WinLibs
GCC 16.2.0, using a release build of Kode, in bytes:

| Program | Flags | Before | After |
|---|---|---|---|
| `basics/hello` | `--release` | 2,070,016 | 286,208 |
| `basics/hello` | none | 6,778,336 | 416,768 |
| `concurrency/pipeline` | `--release` | 2,071,040 | 317,440 |
| `web/api` | `--release` | 2,071,040 | 886,784 |
| `kode.exe` itself | | 13,810,176 | 11,312,128 |

- Building Kode on Windows compiles the runtime twice.
- `crates/kode-cli/tests/binary_size.rs` fails if hello world goes over 400,000
  bytes (1,500,000 from a debug build of Kode) or links the network half.
- The runtime ABI and layout do not change, and neither do macOS and Linux
  builds.
