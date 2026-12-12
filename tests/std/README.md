# Standard-library tests

A standard-library test is a normal Kode program with the same shape as a
`tests/run-pass` case:

- one folder per module: `std/math/`, `std/strings/`, `std/collections/`;
- one `.kode` file per behavior, named after the behavior;
- an optional `.out` file with the exact expected output.

Do not create a folder for a module that does not exist. Do not add a test that
only calls a function and ignores its result.

## Running

While the suite is small, `scripts/test-std.sh` builds the compiler, runs every
program under `std/`, and compares the output with the `.out` file next to it.
The script exits non-zero on the first mismatch. It needs no service.

```sh
./scripts/test-std.sh
```

The runner uses the same `kode run` path as `run-pass`, so it also exercises the
leak check when `KODE_LEAK_CHECK=1` is set. A test that needs a service belongs
in `tests/integration/`, not here.
