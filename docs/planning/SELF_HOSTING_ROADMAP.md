# Kode self-hosting roadmap

Companion to `KODE_AUDIT.md`. This is a milestone plan with dependencies, acceptance
tests and verification criteria, grounded in what the repository actually does, not in
what its documents say it does.

Current baseline (verified 2026-12-16 at commit `759ca58` with `./scripts/selfhost.sh
corpus`, `mir`, `run` and `own`): 9 of 70 run-pass programs lower end to end; 61 are
recorded out of scope with 333 constructs; the synthetic MIR and interpreter specs pass
67/67, and the ownership spec passes 5/5 with 4/4 injected mutations caught. Every
"current" number below was measured with `./scripts/selfhost.sh`; estimates are
judgement for one maintainer at under 10 hours a week and are marked *estimate*.

---

## 1. Where the port actually stands

| Layer | Files | Measured result | Gate command |
|---|---|---|---|
| Lexer | `tokens.kode`, `keywords.kode`, `chars.kode`, `bytes.kode`, `numbers.kode`, `strings.kode`, `lexer.kode`, `dump.kode` | token dumps byte-identical over the whole corpus | `selfhost.sh stage1` |
| Parser + spans | `ast.kode`, `cursor.kode`, `infix.kode`, `expr.kode`, `interp.kode`, `literals.kode`, `collections.kode`, `closures.kode`, `blocks.kode` (`contracts.kode`), `stmt.kode`, `assign.kode`, `matches.kode`, `decls.kode`, `enums.kode`, `types.kode`, `depth.kode`, `parser.kode`, `report.kode` | trees **and** diagnostics identical: 186/186 cases, 64/64 of the port's own files | `selfhost.sh parse` |
| Module graph + names | `modules.kode`, `namespace.kode`, `names.kode`, `suggest.kode` | `E0401`–`E0411` with the oracle's wording and file attribution | `selfhost.sh check` |
| Checker | `sema.kode`, `typing.kode`, `annotations.kode`, `items.kode`, `binding.kode`, `operands.kode`, `scope.kode`, `signatures.kode`, `functions.kode`, `stdlib.kode`, `builtins.kode`, `containers.kode`, `optional.kode`, `members.kode`, `matching.kode`, `throws.kode`, `server.kode`, `unused.kode`, `generics.kode`, `diag.kode` | **195/195 code sets, 195/195 reports byte-identical, self-check 64/64** | `selfhost.sh check` |
| MIR lowering | `lower.kode`, `lower_core.kode`, `lower_stmt.kode`, `lower_expr.kode`, `ops.kode`, `pieces.kode`, `lists.kode`, `classes.kode`, `consts.kode`, `mir.kode` | **67/67** synthetic MIR dumps identical; **9/70** real programs in scope (61 recorded out of scope), 333 constructs out of scope | `selfhost.sh mir`, `selfhost.sh corpus` |
| Interpreter | `eval.kode`, `own.kode` | **67/67** outputs and exit codes identical; **5/5** ownership stress cases silent, 4/4 injected mutations caught | `selfhost.sh run`, `selfhost.sh own` |
| Code generator | — | **absent**; `kode-stage1 build` → "not implemented yet" | `selfhost.sh stage2` (fails) |

Language readiness: **11 of 13** work packets met. Blocked, and deliberately off the
critical path: `WP07 weak` (`E0114`) and `WP08b u8/i32` (`E0303`).

The consequence is simple and worth stating once: **the compiler's front end already
exists in Kode and is verified byte-for-byte. The back end does not exist at all.**

---

## 2. Definition of done

Self-hosting is complete when this single command succeeds from a clean checkout, with no
manual step:

```
./scripts/selfhost.sh all && ./scripts/selfhost.sh stage2 && ./scripts/selfhost.sh compare
```

and all of the following hold:

1. **Stage 0** (Rust) builds, and its dump equals its own second dump (self-check).
2. **Stage 1** is produced by Stage 0 from `selfhost/main.kode`, and its `tokens` and `ast`
   output is byte-identical to Stage 0 on the entire corpus.
3. **Stage 1 `check`** reproduces Stage 0's `--format=json` diagnostics — code, message,
   file, line, column, end column, help, **and order** — on all 70 run-pass and 125
   compile-fail programs.
4. **Stage 1 `build`** compiles `selfhost/main.kode` with `exec` + `clang` and links it
   against the runtime, producing **Stage 2**.
5. **Stage 2** produces byte-identical `tokens`, `ast`, `check`, `mir` and program output
   to Stage 1 on every case, including exit codes.
6. Every `tests/run-pass` program prints its `.out`, exits 0, and is leak-clean under
   `KODE_LEAK_CHECK=1` when compiled by Stage 1 and by Stage 2.
7. `benchmarks/report.md` records per-stage compile time, peak RSS and compiler size.
8. CI (`selfhost` job) fails if any of 1–7 stops holding.

Not part of done, by decision (keep it this way): a backend written in Kode, deleting the
Rust compiler, matching Stage 0's speed, or producing bit-identical objects across stages.

---

## 3. Milestones

Each milestone is one branch, one measurable gate, and lands with its tests and docs.
A milestone is **not** done when the code "mostly works" — it is done when its gate is
green and a negative test proves the gate can fail.

### SH-0 — Harness truth pass (3–4 days)

**Why first.** Two documents currently disagree about readiness (`docs/STATUS.md` says R1;
the harness and `PLAN-self-hosting.md` say R4), and the harness has no gate for the two
commands that matter most for the remaining work (`build`, `corpus` coverage trend).

| Deliverable | File |
|---|---|
| One readiness source of truth, generated by the harness | `scripts/selfhost.sh readiness`, `docs/STATUS.md` |
| `corpus` prints coverage as `N/70 in scope` and fails on regression | `scripts/selfhost.sh` |
| A negative test: each gate is proven to fail when its input is corrupted | `scripts/selfhost.sh` (`--self-test`) |

**Acceptance**
```
./scripts/selfhost.sh readiness         # one level line, no contradictions with STATUS.md
./scripts/selfhost.sh corpus            # prints "9/70 in scope" and 61 out of scope
bash scripts/selfhost.sh --self-test    # every gate reports failure on a corrupted dump
```

**Dependencies:** none.

---

### SH-1 — Code generation: MIR → LLVM IR text → clang (2–3 weeks)

**Why first among real work.** Nothing else can be called self-hosting without it, and it
is the one piece with no design in the repo. Doing it now means every later lowering slice
is verified end-to-end instead of only against a dump.

**Deliverable**

| File | Responsibility |
|---|---|
| `selfhost/llvm.kode` (new, ~600 lines) | MIR → textual LLVM IR. Must mirror `crates/kode-llvm/src/lower.rs` exactly: `alloca` for every local in the entry block, `load`/`store`, `retain`/`release` calls, `rt::` symbol names from the `RT` table, string literals as globals, blocks named `bbN` |
| `selfhost/abi.kode` (new, ~120 lines) | the runtime symbol table and calling convention, mirrored from `kode-llvm/src/lower.rs` (`RT`) and `kode-mir/src/ir.rs` (`RtFn`) |
| `selfhost/build.kode` (new, ~150 lines) | write `module.ll` to a temp path with `write_file`, `exec(clang, ["-O2","-Wno-override-module","-c", ll, "-o", obj], "")`, then link with the embedded runtime archive and `cc`; report clang's stderr verbatim on failure |
| `selfhost/main.kode` | accept `build <file> -o <out>` |

**First target:** the 67 programs already covered by `selfhost/spec/run` plus hello world
and the arithmetic/string/`if`/`while` subset. Do **not** widen lowering in this milestone.

**Acceptance**
```
kode-stage1 build selfhost/spec/run/hello.kode -o /tmp/hello && /tmp/hello   # prints the .out
kode-stage1 build tests/run-pass/variables_scope.kode -o /tmp/vs && /tmp/vs  # matches .out
KODE_LEAK_CHECK=1 kode-stage1 build … && …                                  # no leak report
```
plus a new gate: `./scripts/selfhost.sh emit` compares Stage 1's `.ll` text against a
recorded Stage 0 `.ll` for the spec set.

**Risks**
- *Nondeterministic temporary naming* — the oracle uses `_N` counters; the port must use
  the same counters in the same order or `mir` and `emit` diffs break.
- *Calling convention for closures and tasks* — leave them out of this milestone; fail
  loudly (`"not implemented"`) rather than emit wrong code.

**Stop-and-report gate:** if the IR text cannot be made stable within the milestone, stop
and report the diff rather than changing the oracle.

---

### SH-2 — Lowering: statements and control flow (2–3 weeks)

**Why.** The ledger says `For` (13 programs), "a statement that is not a call" (13),
`Match` (4), `Try`/`Throw` (8), assignments to non-names (6). These are the cheapest wins
and unblock the most programs.

| Deliverable | Files |
|---|---|
| `for` over a range and over a list/map, with the oracle's block order | `lower_stmt.kode`, `lists.kode` |
| `match` lowering (tag switch, payload binding) | `lower_stmt.kode`, `matching.kode` reuse from S3 |
| `try`/`catch`/`finally` and `throw` | `lower_stmt.kode`, `ops.kode` |
| assignment targets: index, field, compound ops | `lower_expr.kode`, `lists.kode` |
| `none`, `??`, `!`, `?.` lowering | `lower_expr.kode`, `ops.kode` (optional scalar pair representation from ADR 0041) |

**Acceptance**
```
./scripts/selfhost.sh mir        # spec cases still 67/67, now N/N for the new cases
./scripts/selfhost.sh run        # outputs and exit codes identical
./scripts/selfhost.sh corpus     # in-scope count rises; the ledger shrinks, never grows
```

**Dependencies:** SH-1 (needs `build` to execute the newly lowered programs). The `mir`
and `run` gates alone are not enough — a lowering that dumps correctly but miscomputes
must fail here.

---

### SH-3 — Lowering: values, classes, generics (3–4 weeks)

**Why.** This is the bulk of the ledger: 33 "index/list this slice cannot type", class
field/method loads, generic instantiation, enum payload objects, closures and function
values.

| Deliverable | Files |
|---|---|
| classes: offsets, defaults, method shapes, constructor order (mirror `classes.kode`) | `classes.kode`, `lower.kode` |
| generics: instantiate per type-argument tuple, name mangling identical to Stage 0 | `lower.kode`, `consts.kode` |
| enum payloads: class-layout object with the tag in the class-id bits (ADR 0039) | `lower_expr.kode` |
| closures, `fn` values, `spawn` thunks | `lower_expr.kode`, `lower_core.kode` |
| string interpolation, list/map literals as owned temporaries | `pieces.kode`, `lists.kode` |

**Acceptance**
```
./scripts/selfhost.sh mir && ./scripts/selfhost.sh run && ./scripts/selfhost.sh own
./scripts/selfhost.sh corpus     # target: >= 45/70
```
The `own` gate must stay green: every new owned value needs the same retain/release
placement as the oracle, and `own` catches a dropped retain by construction (4/4 mutations
caught today).

**Dependencies:** SH-2.

---

### SH-4 — Lowering: the whole corpus (2–3 weeks)

**Why.** The remaining programs are the stdlib-heavy ones: `json`, `process`, `channels`,
`stdlib_collections`, `string_builder`, `stderr_stream`, `request_response`, `file_io`,
`strings_std`.

| Deliverable | Files |
|---|---|
| every runtime call the corpus uses, one row per `RtFn` and per std function | `stdlib.kode` (already the table), `lower_expr.kode` |
| channels and tasks, if in scope for Stage 1 | `lower_expr.kode`, `ops.kode` |
| a machine-readable "why not" for anything that stays out | `selfhost/spec/corpus-out-of-scope.txt` |

**Acceptance**
```
./scripts/selfhost.sh corpus     # 70/70 in scope, 0 constructs in the ledger
```
If a program cannot be supported because the **language** lacks something, that is a
`KODE_AUDIT.md` entry, not a workaround in the port. AGENTS.md already says this: stop and
report rather than invent a workaround.

**Dependencies:** SH-3.

---

### SH-5 — Stage 2 (2 weeks)

**Why.** This is the first moment the claim is true.

**Deliverable**

```
kode-stage1 build selfhost/main.kode -o target/selfhost/stage2/kode-stage2
```

requires that Stage 1 lower **itself**: 64 files, ~13k lines, every construct the port
uses. This is the strongest possible integration test and it will surface ordering bugs
(declaration collection, module load order, const inlining) that a 70-program corpus hides.

**Acceptance**
```
./scripts/selfhost.sh stage2      # S2: Stage 1 compiles itself -> green
./scripts/selfhost.sh compare     # stage1-vs-stage2 dumps identical
./scripts/selfhost.sh all         # every gate
```

**Dependencies:** SH-1 … SH-4.

---

### SH-6 — Equivalence and reproducibility (2 weeks)

**Why.** "Stage 1 and Stage 2 agree" is necessary but not sufficient: both could be wrong
in the same way. Equivalence is therefore always measured **against Stage 0**, never
against each other alone.

Six oracles, in increasing strength:

| # | Oracle | Command | Compared |
|---|---|---|---|
| 1 | tokens | `kode tokens` vs `kode-stage{1,2} tokens` | byte-identical text, spans, line:column, lex-error status |
| 2 | syntax tree | `kode ast` vs stage | byte-identical, including `expr_count` and spans |
| 3 | diagnostics | `kode check --format=json` vs stage | code, message, file, line, column, end_column, help, **order** |
| 4 | MIR | `kode mir` vs stage | byte-identical dump |
| 5 | behaviour | `kode run` vs stage `run`/built binary | stdout, stderr, exit code, leak report |
| 6 | objects | `sha256` of emitted `.ll` and object | identical for the same source and toolchain |

**Acceptance**
```
./scripts/selfhost.sh all && ./scripts/selfhost.sh stage2 && ./scripts/selfhost.sh compare
sha256sum target/selfhost/stage1/*.ll > a; # rebuild from clean
sha256sum target/selfhost/stage1/*.ll > b; diff a b      # reproducible IR
```

**Determinism requirements** (this is where self-hosting projects usually fail):

- **No hash-map iteration in the compiler's own output paths.** Kode maps are
  insertion-ordered, which is a real advantage — do not "optimize" that away.
- **Stable monomorphization order**: instantiation must follow first-use order, as
  `kode-sema/src/check/instantiate.rs` does.
- **Stable temporary numbering** (`_N`) and block numbering (`bbN`) — already the case in
  the port's MIR dump, which is why 67/67 compare byte-for-byte.
- **No absolute paths, timestamps or PIDs** in emitted IR or binaries. If a path must
  appear, make it relative to the workspace root.
- **Fixed seeds** for any set/dict ordering introduced later.

**Dependencies:** SH-5.

---

### SH-7 — CI, measurements, and the long tail (1–2 weeks)

| Deliverable | Acceptance |
|---|---|
| `selfhost` CI job runs `all`, `stage2`, `compare` on Linux x86-64 | job green on a pull request |
| Per-stage numbers in `benchmarks/report.md` | Stage 0/1/2 compile time, peak RSS, binary size, per AGENTS.md rule 8 |
| A deliberate-corruption test | flipping one byte in a recorded dump makes `compare` fail |
| `docs/STATUS.md` readiness section generated by the harness | no hand-maintained numbers |

**Dependencies:** SH-6.

---

## 4. Dependency graph

```
SH-0 (harness truth)
  │
SH-1 (codegen) ──► SH-2 (statements) ──► SH-3 (values/classes/generics) ──► SH-4 (corpus 70/70)
                                                                                │
                                                                                ▼
                                                                          SH-5 (Stage 2)
                                                                                │
                                                                                ▼
                                                                          SH-6 (equivalence
                                                                                & reproducibility)
                                                                                │
                                                                                ▼
                                                                          SH-7 (CI + numbers)
```

Critical path: **SH-1 → SH-2 → SH-3 → SH-4 → SH-5 → SH-6**. SH-0 is a one-week
prerequisite for trustworthy reporting, not for code.

Estimated total: **12–18 weeks of focused work** (3–4.5 months at <10 h/week). The largest
single risk is SH-4, because it is the only milestone whose size is set by the language
rather than by the port.

---

## 5. Feature prerequisites: needed vs not needed

This table exists to stop the project from doing expensive language work "for self-hosting"
that self-hosting does not need.

| Feature | Needed for self-hosting? | Evidence |
|---|---|---|
| `weak` references (WP-07) | **No** | the AST is an arena of `Node` with `int?` ids (ADR 0042); the port's own `own` gate runs leak-clean without `weak` |
| `u8` / `i32` (WP-08b) | **No** | the lexer reads bytes with `bytes(n)`/`get`/`set` and `byte_at`; `selfhost/bytes.kode` already does it. WP-08b is a *language* feature, not a port blocker |
| FFI (`extern fn`) | **No** | clang is invoked through `exec`; the runtime is linked by the Rust-produced archive |
| Streaming `exec` (WP-12) | **No** | `write_file` writes `module.ll`; `exec` runs clang and captures its (short) output |
| Generic constraints (WP) | **No** | the port uses monomorphic containers (`[Node]`, `{string: Type}`) and index-based tables |
| Explicit type arguments | **No** | inference suffices; the port never needs `Box<int>` |
| Async / `await` on I/O | **No** | the compiler is a batch process |
| Debug info / backtraces | **No** | nice to have; not a bootstrap requirement |
| Checked arithmetic | **No**, but **recommended early** | the checker computes constant offsets and indices; silent wraparound in the *compiler* would be a correctness bug (see `KODE_AUDIT.md` C2) |
| Generic interfaces | **No** | interfaces are used non-generically in `contracts.kode` |
| Pattern matching on payload enums | **Yes — done** | `matching.kode`, `enum.kode`, ADR 0039 |
| Generic classes and methods | **Yes — done** | `classes.kode`, `signatures.kode`, ADR 0040 |
| `StringBuilder` | **Yes — done** | IR text emission (SH-1) depends on it, ADR 0044 |
| `stderr` | **Yes — done** | diagnostics on the right stream, ADR 0045 |
| Byte buffers + base literals | **Yes — done** | lexer, ADR 0043 |
| AST arena | **Yes — done** | ADR 0042 |

---

## 6. Bootstrap process, step by step

```
Stage 0   Rust compiler (target/release/kode)          <- never removed; the oracle
   │
   │  kode build selfhost/main.kode -o kode-stage1
   ▼
Stage 1   Kode compiler, built by Stage 0
   │      - tokens/ast/check/mir/run already match Stage 0
   │      - SH-1 adds: build (MIR -> ll -> clang -> link)
   │
   │  kode-stage1 build selfhost/main.kode -o kode-stage2
   ▼
Stage 2   Kode compiler, built by Stage 1
   │      - must equal Stage 1 on every oracle (SH-6)
   │
   │  optional: kode-stage2 build selfhost/main.kode -o kode-stage3
   ▼
Stage 3   fixed point: sha256(stage2) == sha256(stage3)     <- the real bootstrap proof
```

The **fixed-point check** is the one that actually proves self-hosting: two independently
produced binaries from the same source agreeing bit-for-bit. Stage 1 vs Stage 2 agreement
alone does not, because a systematic bug reproduces identically. If the toolchain embeds
paths, drop to the six-oracle comparison instead and record why the binary is not
bit-identical.

---

## 7. Verification strategy

### 7.1 What is compared, and where the risk is

| Risk | Test that catches it | Already in place |
|---|---|---|
| Lexer drift | token dump diff | yes |
| Parser drift / wrong span | tree dump + diagnostic diff, including caret width in characters | yes |
| Checker drift | code set, message, span, hint **and order** | yes |
| Wrong code shape | MIR dump diff | yes |
| Wrong behaviour despite right dump | run output + exit code + shadow RC counts | yes |
| Memory bugs in the compiler itself | `KODE_LEAK_CHECK=1` on every stage | yes |
| Nondeterminism | two builds, `sha256` diff | **SH-6** |
| Backend drift | `.ll` text diff | **SH-1** |
| Silent corpus regression | in-scope count + ledger size | **SH-0** |

### 7.2 Reproducible builds

| Requirement | How |
|---|---|
| Deterministic IR | stable block/temp numbering; no hash-ordered iteration; no timestamps; relative paths only |
| Deterministic objects | clang is deterministic for identical input and flags; keep `-fPIC`, `-O2`, `-Wno-override-module` fixed and recorded |
| Deterministic linking | no build IDs with time; if the platform injects one, strip or record it |
| Recorded provenance | `benchmarks/report.md` and `docs/STATUS.md` generated, not hand-edited |
| Verification command | `sha256sum` of `.ll`, `.o` and the binary across two clean builds, and across Stage 1 vs Stage 2 |

### 7.3 Negative tests (the gates must be able to fail)

Each gate needs one deliberately corrupted input that it rejects:

- truncate a recorded token dump → `stage1` fails
- change one caret column in a recorded diagnostic → `parse`/`check` fail
- rename one MIR temporary in a recorded dump → `mir` fails
- drop one `retain` in a lowered program → `own` fails (already proven: 4/4 mutations caught)
- remove one construct from the ledger without fixing it → `corpus` fails
- flip one byte in Stage 2's output → `compare` fails

---

## 8. What stays outside Kode, permanently

| Component | Why it stays | Consequence |
|---|---|---|
| LLVM + clang | ADR 0035; `-O2` is the entire optimization strategy (one MIR pass) | a Kode build needs clang on PATH; cross-compilation needs a target sysroot |
| The C linker (`cc`) | produces the ELF/Mach-O/PE | the linker error path must be good (see `KODE_AUDIT.md` C4) |
| The runtime archive (`kode-rt`, Rust) | strings, lists, maps, JSON, HTTP, TLS, PostgreSQL, channels | runtime bugs require rebuilding programs; the archive is 61 MB embedded |
| The Rust compiler (Stage 0) | the oracle | kept forever, and used by `selfhost.sh` to bootstrap |

This is a legitimate, well-precedented shape (Go's `cmd/compile` still depends on the
toolchain's linker; Rust still bootstraps through `stage0`). It is not a failure to finish.

---

## 9. Effort summary

| Milestone | Estimate | Cumulative |
|---|---|---|
| SH-0 harness truth | 3–4 days | 0.5 week |
| SH-1 codegen | 2–3 weeks | 3.5 weeks |
| SH-2 statements/control flow | 2–3 weeks | 6.5 weeks |
| SH-3 values/classes/generics | 3–4 weeks | 10.5 weeks |
| SH-4 corpus 70/70 | 2–3 weeks | 13.5 weeks |
| SH-5 Stage 2 | 2 weeks | 15.5 weeks |
| SH-6 equivalence + reproducibility | 2 weeks | 17.5 weeks |
| SH-7 CI + numbers | 1–2 weeks | 19 weeks |

**Total: 12–19 weeks** (3–5 months at <10 h/week). The range is wide because SH-4 is set by
the language surface, not by the port.

This runs in parallel with the 1.0 track in `KODE_AUDIT.md` §9, because the only shared
items are Phase 0.1 (unreadable-input diagnostics) and 0.2 (linker stderr), both of which
make the *port's own* build loop pleasant rather than possible.

---

## 10. Milestone checklist (copy into the issue tracker)

- [ ] **SH-0** readiness has one source of truth; `corpus` prints `9/70`; every gate fails on a corrupted dump
- [ ] **SH-1** `kode-stage1 build` produces a runnable binary for the spec set; `.ll` diff gate green
- [ ] **SH-2** `for`/`match`/`try`/assignment targets lower; `mir`, `run`, `own` green; ledger smaller
- [ ] **SH-3** classes, generics, enum payloads, closures lower; corpus ≥ 45/70
- [ ] **SH-4** corpus 70/70; ledger empty or every entry justified as a language gap
- [ ] **SH-5** Stage 1 compiles itself; Stage 2 runs; `compare` green
- [ ] **SH-6** six oracles green against Stage 0; two clean builds produce identical `.ll`/objects
- [ ] **SH-7** CI runs `all` + `stage2` + `compare`; per-stage numbers recorded

When all eight are checked, Kode is self-hosted in the only sense that matters: a compiler
written in Kode builds a compiler written in Kode, and both agree with the Rust oracle on
everything the test suite can observe.
