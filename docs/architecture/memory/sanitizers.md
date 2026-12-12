# Memory Sanitizers

## AddressSanitizer and LeakSanitizer

AddressSanitizer and LeakSanitizer require the Rust runtime, native LLVM object generation and generated executable to be instrumented consistently. A plain Clang-built Kode executable is not covered by instrumenting only `kode-rt`.

A supported macOS/Linux recipe will need Rust sanitizer support for the runtime and a backend capable of LLVM sanitizer instrumentation.

## UndefinedBehaviorSanitizer

UBSan can be used for runtime unit tests once Rust and test dependencies are built with matching sanitizer flags.

## ThreadSanitizer

TSan is needed to investigate retain-vs-last-release races. TSan support depends on the host platform and Rust toolchain. It will be recorded only when a complete runtime and executable are actually instrumented.

## Current status

No sanitizer run is recorded in this audit. Unit leak checks and conformance runs passed but do not prove ASan or TSan cleanliness.
