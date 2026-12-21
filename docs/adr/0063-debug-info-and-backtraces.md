# 0063 — Opt-in line tables and runtime backtraces

Status: accepted
Date: 2026-12-17.

## Context

Kode emitted no DWARF and runtime errors had no stack trace. `kode build`
had `--debug` only to skip the MIR optimizer; `-g`/`--debug-info` did not
exist. A failing program could name a line in one runtime helper but not the
Kode call chain that reached it.

Debug information changes binary contents and embeds source paths, so it must
stay opt-in. Default builds, ABI 0006 and runtime layout must not change.

## Decision

1. **Flags.** `kode build` and `kode run` accept `-g`/`--debug-info` (emit
   line tables; optimization stays on) and `--debug` (skip MIR optimization
   and emit line tables, as before plus debug info). Neither is on by default.
   `kode test` accepts the same flags. The emitted IR of a default build is
   byte-for-byte unchanged.

2. **Source lines in MIR.** Each MIR instruction and terminator carries the
   source line of the expression or statement that produced it. A parallel
   `Block.lines`/`term_line` keeps old MIR shapes unchanged; synthetic
   optimizer instructions use `0` (no location). Function setup instructions
   in the IR prologue have no location.

3. **LLVM metadata.** `kode_llvm::emit_with_debug` adds a `DICompileUnit`,
   `DIFile`, `DISubprogram` per generated function, and `DILocation` for each
   instruction and terminator. Only the primary source file name and line
   are recorded: imported files currently attribute their lines to the main
   file. The module includes `!llvm.module.flags` for DWARF 4 and debug-info
   version 3. No `-g` flag is passed to clang or `kode-codegen`; the metadata
   in the IR is enough to emit line tables.

4. **Runtime backtrace.** Debug IR calls `kode_debug_enable()` from `main`.
   `fatal` and `kode_uncaught` print a `backtrace:` section only when that
   flag is set, so default programs are unchanged. Frames are captured with
   `backtrace` (Linux, macOS) or `RtlCaptureStackBackTrace` (Windows).
   - **Linux:** resolve addresses with `addr2line -e <exe> -f -C` (falling
     back to raw addresses if the tool is missing).
   - **macOS:** the linker keeps DWARF out of the executable, so the debug
     link runs `dsymutil -o <exe>.dSYM <exe>` while the object is still
     present and the runtime resolves with `atos -o <dSYM>/... -i -l <base>`.
   - **Windows:** capture works but the runtime does not ship a PDB reader;
     it prints raw addresses. File:line backtraces are documented as Linux
     and macOS only for this slice.

5. **Defaults and cost.** A default build emits the same IR, links the same
   way, creates no `.dSYM`, and prints the same runtime error (no
   `backtrace:`). Debug builds embed source paths (privacy note in the
   guide), are larger, and on macOS require `dsymutil`. ABI 0006 is
   preserved; no runtime object layout changed. The runtime gains
   `kode_debug_enable`; it does not change existing symbols.

6. **Limits.** Lines are statement/expression granularity. Imported files
   are attributed to the main file. Inlining is resolved by `atos -i` on
   macOS and `addr2line` on Linux; platform tools are not bundled. Coverage
   is not part of this ADR.

## Consequences

- `kode build --debug` / `-g` produces a program whose runtime failure prints
  Kode file:line frames.
- The runtime calls `addr2line`/`atos` on the error path; if they are absent
  the trace degrades to raw addresses instead of crashing.
- Future work can add per-file debug locations, Windows PDB symbolization,
  and inlining display tuning.

## Alternatives rejected

- **Always-on debug info.** Changes default binary size, embeds paths and
  breaks the "default builds unchanged" rule.
- **Embedding DWARF in Mach-O executables.** macOS linker behavior keeps it
  in `.dSYM`, and shipping a custom parser to fight that is not worth it;
  `atos` is the platform tool.
- **A third-party symbolizer crate in the runtime.** The runtime already has
  a process runner; spawning `addr2line`/`atos` keeps default binaries small
  and avoids C dependencies.
