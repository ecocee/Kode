# Architecture

How the compiler and runtime are built. The short overview is [../ARCHITECTURE.md](../ARCHITECTURE.md).

- [Compiler](compiler.md) — the pipeline from source to a native binary.
- [MIR](mir.md) — the intermediate representation and its rules.
- [Diagnostics](diagnostics.md) — spans, codes and renderers.
- [Memory model](memory-model.md) — reference counting and its limits.
- [Testing](testing.md) — the test layers and what each one proves.
- [Self-hosting](self-hosting.md) — the Kode port of the front end.
- [Standard-library boundaries](stdlib-boundaries.md) — intrinsic, runtime, native, Kode or package.
- [Memory safety](memory/safety-audit.md) — the audit and the memory notes.

The decisions behind this design are in [../adr/](../adr/).
