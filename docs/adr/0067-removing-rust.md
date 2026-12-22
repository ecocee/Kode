# 0067 — Removing Rust: pinned stage-0 bootstrap, fixed point, runtime port

Status: proposed. Date: 2026-12-22.

## Context

ADR 0001 made the compiler a Rust program. The self-hosted port in `selfhost/`
now covers the lexer, parser, checker, MIR and ownership interpreter, and SH-1
has started code generation: `selfhost/abi.kode` mirrors the runtime symbol
table and `selfhost/llvm.kode` emits LLVM IR for the first program subset,
gated by `./scripts/selfhost.sh emit` against the Rust backend's program
output. The goal is a compiler and runtime written in Kode, with Rust removed
from the build and release path. This ADR sets the bootstrap and removal rules
so the last step does not depend on a compiler or runtime that is about to be
deleted.

## Decision

### 1. Bootstrap from a pinned, checksummed stage-0 release binary

- Building Kode from source uses a released Kode compiler binary as stage 0.
  The binary is downloaded from the project's release artifacts, not built
  with a Rust toolchain.
- The exact stage-0 version and the SHA-256 checksum of each supported
  platform's archive are pinned in the repository. The build script downloads
  the archive, verifies the checksum, and refuses to run when the checksum or
  file is missing or does not match.
- Only explicitly supported targets are pinned; Windows remains out of scope
  for now.
- A new stage-0 binary is adopted only by a committed update of its version and
  checksums, and only after the previous release has passed the fixed-point
  check below. The stage-0 binary is kept as a release artifact so an old
  commit remains buildable.
- Stage 0 is used to build the new compiler and run the conformance suites. It
  is not the authority for expected outputs: the checks in `tests/` and the
  self-host fixtures remain the contract.

### 2. Fixed-point rule for self-hosting

The `.kode` compiler is considered self-hosted when it reaches a fixed point:

- Stage 1 is `selfhost/main.kode` built by the pinned stage-0 binary.
- Stage 2 is `selfhost/main.kode` built by that stage-1 binary.
- Stage 1 and Stage 2 must produce identical output: the same compiler binary
  bytes (or the same normalized artifacts where the platform cannot promise
  bit-identical binaries) and identical dumps on the self-host corpus
  (tokens, AST, diagnostics, MIR, and emitted LLVM IR). A difference is a bug
  until explained and removed; it is not accepted as tolerable drift.
- This two-build equality is a CI gate. It is the point at which the `.kode`
  compiler can build itself without help from the Rust compiler.
- The Rust compiler is removed from the active build and release path only
  after the fixed-point gate is green and the runtime port below is complete.
  The Rust sources remain available in git history for provenance and until
  then are not edited for new features.

### 3. Runtime port and required intrinsics

`kode-rt` is ported to Kode subsystem by subsystem, each behind the existing
C-ABI boundary (ADR 0062) so programs and the LLVM backend keep the same
calling convention. A subsystem replaces its Rust implementation only when its
differential tests show the same output, exit codes, errors and leak-check
results as the Rust runtime. The order is:

1. allocator, reference counts and the object/string headers;
2. printing, formatting and the string builder;
3. lists, maps and the value/optional boxing paths;
4. files, standard streams, environment and processes;
5. concurrency: threads, channels and synchronization;
6. the C FFI boundary and any remaining runtime helpers needed by compiled
   programs.

The Kode runtime cannot perform these operations from pure Kode alone, so the
port is supported by a small platform layer exposed as intrinsics (implemented
per target with the C FFI boundary, and declared in the ABI table rather than
called directly by generated code):

- **Raw memory**: allocate, reallocate, free, copy/move bytes, compare and
  read/write machine words; object headers and reference-count updates build on
  these.
- **Syscalls and OS services**: process exit and arguments, environment,
  monotonic and wall-clock time, file open/read/write/close/stat/rename/
  remove, directory listing, and standard stream errors. Each target maps its
  own calls behind the same Kode-level interface.
- **Threads**: thread spawn and join, mutex lock/unlock, condition variables,
  atomics for reference counts, and a thread-local or equivalent mechanism for
  per-thread state (error state and allocation bookkeeping).
- **Runtime services with no portable syscall**: formatted number conversion
  support if not written in Kode, NaN/infinity checks, and stack/trace support
  where the platform requires a helper.

Intrinsics are the only target-specific code. They stay small, audited and
tested against the Rust runtime's behavior before the corresponding Rust
subsystem is removed.

### 4. Removal criteria

Rust is removed when all of the following hold:

- the pinned stage-0 binary builds the compiler and the fixed-point gate is
  green;
- the runtime port is complete and its differential suite passes with the Rust
  runtime archive no longer linked;
- the release process produces the compiler, runtime and stage-0 archive from
  the Kode build without invoking `cargo`;
- documentation, status files and scripts no longer instruct users to build
  the compiler with a Rust toolchain.

After removal, the Rust directories and CI steps are deleted in one reviewed
change, and the last Rust-built compiler release remains the pinned stage-0
bootstrap. This ADR does not delete any Rust code.

## Consequences

- Users can build Kode from a verified release binary without a Rust toolchain.
- A fixed-point failure blocks removal; it is visible in CI instead of being
  discovered after deleting the Rust compiler.
- The runtime port has a concrete intrinsic surface and a subsystem order, so
  each replacement can be tested before the next one starts.
- Until removal, Rust and Kode implementations coexist and both must pass the
  conformance and differential gates.

## Alternatives rejected

- **Keep Rust as the permanent compiler and runtime**: violates the
  self-hosting goal and keeps two implementations of every feature forever.
- **Bootstrap from source with a Rust toolchain**: keeps Rust in the build path
  and makes the first build depend on the toolchain being installed.
- **Trust an unpinned stage-0 download**: a changed or corrupted binary would
  compile untrusted code with no check.
- **Require only one self-build**: a compiler that builds itself once can still
  differ from the compiler it produces; comparing stage 1 and stage 2 is the
  fixed-point check.
- **Port the runtime in one step**: too large to test; replacing it subsystem
  by subsystem behind the ABI boundary keeps each change verifiable.
