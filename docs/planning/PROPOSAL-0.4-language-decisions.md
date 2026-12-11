# Proposal: three language decisions for 0.4

Status: **proposal only.** Nothing here is implemented, and no semantic change
should be made before the maintainer approves it. Each section states what the
compiler does today (measured, not read from a plan), what the change would be,
what it costs, and what would have to be true to ship it.

## 1. Checked arithmetic

### Today

`int` is a 64-bit signed integer, and `+ - *` wrap. Verified on 0.3.11:

```console
$ kode run wrap.kode        # a = 9223372036854775807
-9223372036854775808        # a + 1
-2                          # a * 2
9223372036854775807         # -9223372036854775807 - 2
```

A literal that does not fit is a lexer error, not a wrap: `9223372036854775808`
gives `E0005: this integer is too large`. Division by a literal zero is
`E0204: division by zero`; a division by a value that turns out to be zero goes
through the runtime's checked-division helper.

ADR 0009 says "`+ - *` wrap on overflow for now; checked arithmetic is planned",
and `docs/reference/spec/02-types-variables.md` and `docs/STATUS.md` repeat it. So the
documents agree with the compiler and disagree with the *intent*: the intended
behaviour is checked, the shipped behaviour is wrapping, and nothing marks the
gap except the word "for now". That is the discrepancy this section is about.

### What checked arithmetic would mean

Arithmetic that cannot produce a wrapped result:

- `a + b`, `a - b`, `a * b` raise a runtime error when the mathematical result
  does not fit in `int`, with a stable code (a new `E0205`-class code is the
  natural neighbour of `E0204`), the same way division by zero does.
- The error is catchable where the program already catches errors: inside `try`
  / `catch`, like every other runtime failure, because Kode's error model is a
  pending-error slot rather than a trap (ADR 0012).
- Compile-time evaluation keeps folding, and now reports an overflow at compile
  time instead of seeing the wrapped value: `9223372036854775807 + 1` written
  out in full is a compile error.

### Options

| Option | Semantics | Cost |
| --- | --- | --- |
| **A. Checked by default** (recommended) | overflow raises a catchable error | every `+ - *` gains a branch or `llvm.sadd.with.overflow`; ~10–20% on arithmetic-heavy loops until LLVM folds the check away |
| B. Wrapping operators | `+%`, `-%`, `*%` opt in to wrapping; `+` checked | same cost as A, plus surface syntax and spec text |
| C. Keep wrapping | no change | the gap between ADR 0009 and the compiler stays, and a language that says "checked arithmetic is planned" ships releases that silently wrap |

Option A keeps ADR 0009's direction and needs no new syntax. Option B is what
Rust chose and is the better long-term shape *if* wrapping is something programs
genuinely need — hash functions and PRNGs do, and they currently rely on it.
Because it is easier to add an opt-out operator later than to take one away, the
recommendation is **A now, B in the same release if a real program needs it**.

### Compatibility

This is a semantic change and a behaviour break for any program that depends on
wrapping today. The repository's own tests would notice: `tests/run-pass/
int_arith.kode` and `int_min` exercise the boundary. The mitigation is a release
note and a spec version bump (0.4), not a compiler flag; a per-file
`--wrap-arithmetic` switch would double the language's arithmetic semantics.

### Changes it needs

- `kode-mir`: arithmetic lowering emits checked operations (the MIR already has
  a checked-division helper, so the pattern exists).
- `kode-llvm/src/lower.rs`: `llvm.sadd.with.overflow` / `smul.with.overflow`,
  and a branch to the error path.
- `kode-rt`: one function that raises the overflow error with the code and
  message, beside the division-by-zero one.
- `kode-sema`: constant folding reports the overflow, and a new code is added to
  the table so `kode explain` answers it.
- `docs/reference/spec/02-types-variables.md`, ADR 0009, `docs/STATUS.md` limits.

### Tests

1. `tests/run-pass`: each of `+ - *` at the boundary producing the wrapped value
   today becomes a `tests/compile-fail` (constant folding) or a runtime-error
   test plus a `catch` that observes the code.
2. A performance check: the benchmark suite's `fib` and `loop_mod` before/after,
   reported in the same way as the current report, with the regression stated.
3. A leak check on the error path: an overflow inside `try` must not leak the
   object holding the message.
4. A self-host gate: `selfhost.sh check` and `mir` over the fixtures that use
   arithmetic, so the port cannot diverge on the boundaries.

## 2. `weak` references

### Today

Every heap value is reference counted; the compiler inserts `retain`/`release`
in `kode-mir/src/lower/`. Cycles leak, and the runtime proves it:
`KODE_LEAK_CHECK=1` reports `kode: memory leak: N object(s) were never freed` and
exits 3. `benchmarks/leaks/report.md` measures three shapes: a broken back-edge
(clean), a two-object cycle (2 leaked) and a 10,000-object ring (10,000 leaked).

ADR 0038 is **proposed**, not accepted: it designs `weak T` fields, the
`weak` keyword, project-wide support for back-links (a tree whose children point
at their parent), upgrade at use (`w.parent!.name`), and the failure mode when
the target is gone. There is no compiler or runtime support, and `docs/architecture/
memory-model.md` currently tells users to break cycles by hand.

### What the change would be

Adopt ADR 0038 as written: a `weak` field is non-owning, does not retain, and
does not keep its target alive; reading through it yields the value if it is
still alive and a diagnosed failure otherwise.

### Compatibility

`weak` is a new keyword. Any program using `weak` as an identifier today breaks
— there is no such identifier in `tests/`, `examples/` or `selfhost/`. The object
header does not change, but the field layout of classes with `weak` fields does,
and the ABI marker string (`abi=0006`, checked by `kode doctor` and by the
runtime's own layout check) must move to `0007` so a mismatched runtime is
refused rather than misread.

Worth stating plainly: this does **not** make cycles collectable. It gives the
programmer a way to not create them in the first place. A cycle collector is a
different, larger decision and is not proposed here.

### Changes it needs

- Parser and AST: `weak` in a field type position.
- Sema: `weak T` only on class fields (not locals, parameters, list items), an
  upgrade operator or checked read, and an error for a `weak` field used without
  one.
- MIR: skip retain/release insertion for weak fields, emit the upgrade helper.
- Runtime: the upgrade/clear pair and the header flag, plus the leak checker
  counting only owning references.
- Spec, ADR 0038 status, `docs/architecture/memory-model.md`.

### Tests

1. A new `tests/leak/` (there is none today): the three shapes from
   `benchmarks/leaks` rewritten with
   `weak`, run with `KODE_LEAK_CHECK=1`, expecting exit 0.
2. A `tests/compile-fail/` case per restriction (`weak` on a local, upgrade
   missing, `weak` of a non-class).
3. A runtime test where the target is released first and reading gives the
   diagnosed failure, not a use-after-free.
4. `selfhost.sh check` over the same programs, since the port shares the checker.

## 3. Windows release reliability

### Today

`kode doctor`'s cross-target list includes `windows-x86_64`, and
`docs/reference/platforms.md` says: "CI builds, tests and publishes an archive; it has
never been run by hand on a Windows machine". The archive's runtime pack is
listed as `unverified`, and the installer is unsigned.

CI does more than that, which is why the platform is a preview rather than an
unknown: the `test` matrix has a `windows-latest`/`windows-x86_64` entry running
`cargo test --workspace` with the GNU toolchain and MinGW-w64 `gcc`, and the
release workflow's `windows` job runs `cargo check`, `cargo test`, a release
build, then a smoke test that runs the built compiler (`kode doctor`,
`kode --version` matched against the tag, and `kode run` on a hello program on
the runner). The installer is built and checksummed there too.

So the compiler works on Windows in CI. What has never happened is a person
installing it, running it, and reporting the result; and the shipped runtime
pack (`tools/packs/windows-x86_64`) has never been exercised natively.

### What "reliable" would mean

- The published archive is installed and used on a real Windows machine, once,
  with the result recorded in `docs/reference/platforms.md`.
- `kode doctor` on that machine succeeds for compile, link and runtime.
- The installer is signed, or the documentation stops implying it will be
  (SmartScreen currently warns; `docs/reference/windows.md` says so).

### Proposed steps

1. Record one manual run: install from the release archive, `kode doctor`,
   `kode run examples/basics/hello.kode`, `kode build --release`, run the binary.
   Update the "How it was validated" row in `docs/reference/platforms.md` from "never run
   by hand" to the date and version.
2. Add a CI job that runs the *released* archive's `kode` on `windows-latest`
   and builds something with it, so a broken pack is caught before the release is
   announced rather than after. The existing smoke test builds the compiler from
   source; this would test the artifact.
3. Signing is a business decision, not a code change; until then the installer
   page should link to the SmartScreen instructions.

### Tests

The manual run above, plus a CI assertion that the pack's `status` field says
`verified` for any target whose archive is offered for download, so an unverified
pack cannot be advertised as supported by omission.

## Recommendation order

1. **Checked arithmetic** first: it is a correctness issue in the language, the
   documents already promise it, and it is testable against the existing suite.
2. **`weak`** second: it needs an ABI bump, so it should travel with 0.4 and the
   ADR must be accepted first.
3. **Windows** in parallel: the manual run is an afternoon and changes what the
   documentation is allowed to say.
