# Architecture

This is the entry point to Kode's design. Detailed pages live under
[architecture/](architecture/README.md); this page only shows how the parts fit.

## Pipeline

1. **Front end (Rust).** `kode-syntax` lexes and parses; `kode-diagnostics`
   owns spans, codes and rendering; `kode-sema` resolves modules, checks types
   and emits diagnostics; `kode-mir` lowers checked programs to a typed MIR and
   verifies ownership rules.
2. **Backend.** `kode-llvm` emits textual LLVM IR. `kode-toolchain` selects
   `clang`/LLVM or the bundled code generator, and `kode-link` links the object
   with the platform linker and the embedded `kode-rt` archive selected by
   `kode-target`.
3. **Runtime.** `kode-rt` is a C-ABI static library embedded in the compiler:
   reference-counted heap values, strings, lists, maps, JSON, HTTP/TLS,
   PostgreSQL and process support. Programs are single native binaries with no
   shared runtime and no garbage collector.
4. **Self-hosted port.** `selfhost/` is a Kode implementation of the front end
   and a MIR walk. It is compared byte for byte with the Rust compiler. It has
   no code generator and cannot bootstrap itself yet; see
   [architecture/self-hosting.md](architecture/self-hosting.md).

## Contracts

- **Runtime ABI and layout** are published as a marker string checked by the
  compiler and `kode doctor`. See [VERSIONING.md](VERSIONING.md) and
  [architecture/compiler.md](architecture/compiler.md).
- **Memory model** is reference counting with `weak` references and no cycle
  collector. See [architecture/memory-model.md](architecture/memory-model.md).
- **Diagnostics** have stable codes, hints and JSON output. See
  [architecture/diagnostics.md](architecture/diagnostics.md) and
  [reference/errors/index.md](reference/errors/index.md).
- **Language specification** is [reference/spec/](reference/spec/);
  architecture decisions are in [adr/](adr/README.md).

## Detailed pages

- [Compiler pipeline](architecture/compiler.md)
- [MIR and its rules](architecture/mir.md)
- [Diagnostics](architecture/diagnostics.md)
- [Memory model](architecture/memory-model.md)
- [Memory safety audit](architecture/memory/safety-audit.md)
- [Standard-library boundaries](architecture/stdlib-boundaries.md)
- [Testing layers](architecture/testing.md)
- [Self-hosting status](architecture/self-hosting.md)
