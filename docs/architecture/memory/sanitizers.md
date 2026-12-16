# Memory sanitizers

Kode runs the conformance suite with generated programs compiled through a
sanitizer when `KODE_SANITIZE` is set. The compiler passes the sanitizer flags to
clang for compile and link (`crates/kode-llvm/src/clang.rs`,
`crates/kode-link/src/link.rs`). The Rust runtime is built normally, so it is not
compiled with the sanitizer instrumentation.

## Supported sanitizers

| Value | Sanitizer | Scope |
| --- | --- | --- |
| `address` | AddressSanitizer / LeakSanitizer | generated code; ASan interposes the allocator, so runtime allocations are checked, but memory accesses inside the runtime are not instrumented |
| `undefined` | UndefinedBehaviorSanitizer | generated code only; runtime Rust code is not instrumented |
| `thread` | ThreadSanitizer | generated code; runtime memory accesses are not instrumented, so races inside the runtime are not reliably detected |

Run one manually:

```bash
./scripts/sanitize.sh address
./scripts/sanitize.sh undefined
./scripts/sanitize.sh thread
```

The script first runs `scripts/sanitize-negative.sh`: it builds one deliberately
faulty C program under the selected sanitizer and requires a non-zero exit with
a sanitizer report. The temporary program is removed afterwards and is not
part of the repository or any Kode build. It then rebuilds the compiler and
runs `cargo test -p kode-cli --test conformance` with `KODE_SANITIZE` set.
Sanitizer builds also pass `-fno-sanitize-recover=all` so an UndefinedBehavior
report fails the process instead of only printing a warning.

`cargo test --workspace` also remains required.

## CI coverage

`.github/workflows/ci.yml` runs the `sanitize` job as a matrix over `address`,
`undefined` and `thread` on Linux x86-64. The three jobs run in parallel. The
ThreadSanitizer job lowers `vm.mmap_rnd_bits` to 28 when the runner kernel uses a
higher value, because TSan can abort with `unexpected memory mapping` before the
program runs on Ubuntu 24.04's default 32-bit mmap randomization.

## Limits

- ASan and TSan cannot be combined; each run enables one sanitizer.
- The Rust runtime itself is not instrumented by these flags. Defects inside
  runtime Rust code are covered by Rust unit tests, `KODE_LEAK_CHECK=1` and the
  fuzz targets, not by generated-program sanitizer runs.
- `KODE_LEAK_CHECK=1` proves allocation balance at process exit; sanitizers catch
  use-after-free, undefined behavior and data races that leak checks cannot.
- LSan is folded into ASan on Linux.
