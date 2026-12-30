# Production readiness tracker

> This is a dated baseline snapshot (2026-12-10, `kode 0.3.12`), not current
> status. Checked arithmetic and optional scalar lists and maps have landed since; use
> [STATUS.md](../STATUS.md) and [ROADMAP.md](ROADMAP.md) for what exists today.
>

Status at snapshot: **Phase 0 complete — waiting for approval of Phase 1.** This file is the
working tracker for the production plan in
[PLAN-production-architecture.md](PLAN-production-architecture.md). It records a
reproducible baseline, every known issue with an owner and a verification
criterion, and the exact scope of Phase 1. It changes no compiler, runtime, ABI
or language behaviour.

Baseline: `main` at `93e7d0d`, 2026-12-10, macOS 27.2 arm64, rustc 1.97.1,
Apple clang 21.0.0, `kode 0.3.12`.

---

## 1. Baseline (measured, not read from a plan)

| Check | Result |
| --- | --- |
| `cargo build --workspace` | ok |
| `KODE_LEAK_CHECK=1 cargo test --workspace` | **334 passed, 0 failed** across 48 suites |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean (exit 0) |
| `cargo fmt --all --check` | clean (exit 0) |
| `./scripts/status.sh --check` | up to date (exit 0) |
| `python3 scripts/site_status.py --check` | up to date (exit 0) |
| `./scripts/selfhost.sh all` | exit 0 |

Self-host parity:

| Gate | Result |
| --- | --- |
| stage0 / stage1 | green (lexer parity over the corpus) |
| parse | **183/183** trees and diagnostics byte-identical |
| check | **187/187** codes; report text byte-identical |
| mir | **67/67** dumps byte-identical |
| run / modules / own / report | green |
| corpus | **8/8 in scope**, 57 programs recorded out of scope (323 constructs) |
| work packets | 11 met, 2 blocked (`weak`, fixed-width ints) |

Tree size: 65 run-pass programs, 122 compile-fail programs, 99 error codes,
48 ADRs, 13 spec chapters.

Binary size (`kode build --release`, stripped, macOS arm64):

| Program | Bytes | Size |
| --- | ---: | ---: |
| `examples/basics/hello.kode` | 301,760 | ~295 KB |
| `examples/web/api.kode` | 436,248 | ~426 KB |

Both are under the 1 MB budget. `PLAN-v1.md`'s 1,077,600-byte figure is stale or
refers to a TLS-linked program; it must be replaced by one number per class of
program.

Benchmarks (`benchmarks/report.md`):

- Provenance: source `ebfa358`, `kode 0.3.12`. **Older than this baseline**, so it
  must be regenerated before any performance claim.
- Median wall clock: `fib` 4 ms vs C 59 ms (MIR inlining; not a language
  comparison), `loop_mod` 12 vs 12, `sieve` 31 vs 13 (2.41x), `mandel` 13 vs 11
  (1.15x), `collatz` 204 vs 153 (1.33x).

Toolchain (`kode doctor`): target `macos-aarch64`, backend clang 21.0.0, runtime
`core+net` 53,991 KB embedded, **ABI 0006**, layout `list-v1` verified.

---

## 2. Reproductions

### 2.1 Reference-field limit (memory)

Generated classes with 63, 64 and 65 string fields, each field assigned a
runtime-built string, then run with the leak checker:

```text
N=63  kode check: exit 0   KODE_LEAK_CHECK=1 kode run: exit 0, no leak
N=64  kode check: exit 0   KODE_LEAK_CHECK=1 kode run: exit 0, no leak
N=65  kode check: exit 0   KODE_LEAK_CHECK=1 kode run: exit 0, no leak
N=1000 kode check: exit 0  KODE_LEAK_CHECK=1 kode run: exit 0, no leak
```

Finding: PR-02 landed the scalable descriptor (layout v3, ADR 0050). The
64th-field leak and the 65+ shift panic are fixed; `E0237` is retired for
classes and enum payloads.

### 2.2 ABI validation gap (reproduced)

The pre-weak runtime (commit `fa2ca52`, class fields at offset 24) and the
current runtime (fields at offset 40) publish the **same** layout tag:

```text
kode-layout/abi=0006/list=list-v1/len=16/cap=24/data=32/hdr=16
```

A program built with the current compiler against the old archive:

```text
KODE_RT_LIB=/tmp/kode-old/target/debug/libkode_rt.a \
  kode build /tmp/classprog.kode -o /tmp/classprog_old
# build exit 0 — the archive was accepted

/tmp/classprog_old
# Bus error: 10 (SIGBUS, exit 138)
```

The same program against the current archive prints `x y` and exits 0. The
compiler cannot tell the two layouts apart, so a stale archive links and the
binary dies at run time. This is the highest-priority Phase 1 fix.

---

## 3. Issue register

Severity: **Critical** = wrong code / memory corruption reachable from a normal
build; **High** = safety gap or a missing gate; **Medium** = production limit;
**Low** = documentation or ergonomics.

Owner: `agent` = implementation task; `maintainer` = decision or gate.

| ID | Area | Issue | Sev | Evidence | Owner | Verification | Phase | Status |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| PR-01 | ABI | Layout tag covers list/header only; class base and weak fields are not encoded, so a stale archive is accepted | Critical | §2.2: old archive accepted, SIGBUS | agent | Tag encodes class/weak/list/map offsets; an old-archive fixture is refused; new-build test | 1 | **Open (reproduced)** |
| PR-02 | Memory | Reference mask is one `i64`; a class is capped at 63 fields by `E0237` | Medium | §2.1 | agent | Scalable descriptor; 62/63/64/65 plus 1,000-field tests; no cap | 1 | **Done (layout v3)** |
| PR-03 | MIR | MIR ownership/retain-release verifier (states, balance, ABI contract) | High | audit M7; `verify.rs` extended | agent | Verifier rejects seeded imbalance and invalid state; full suite green | 1 | **Done (PR #37)** |
| PR-04 | CI | Sanitizer coverage (ASan, UBSan, TSan) via KODE_SANITIZE and scripts/sanitize.sh | High | scripts/sanitize.sh; ci.yml sanitize matrix | agent | ASan/UBSan/TSan conformance green locally on macOS; Linux CI matrix added, remote run pending | 1 | **Done locally; CI pending** |
| PR-05 | CI | No fuzzing for lexer, parser, diagnostics or MIR verifier | High | `fuzz/` targets and seeded smoke | agent | Fuzz targets with a corpus; no crash in a timed run | 1 | **Implemented locally; remote CI and 1-hour run pending** |
| PR-06 | Memory | Strong `Shared`/class cycles leak; `weak` only makes them avoidable | High | `benchmarks/leaks/report.md`; `cycle` 2, `ring` 10,000 | maintainer | Docs say "cycle-avoiding"; weak stress tests; no collector claim | 2 | Accepted limitation |
| PR-07 | Language | Silent integer overflow on `+ - *` | High | ADR 0009; proposal §1 | maintainer | Checked by default in the new edition; wrapping operators opt-in | 3 | Open (decision) |
| PR-08 | Tooling | LSP navigation scans text, not an AST/type index | Medium | `crates/kode-cli/src/lsp/nav.rs` | agent | Semantic definition/references/rename tests | parallel | Open |
| PR-09 | Tooling | Diagnostic JSON is unversioned; no project/API JSON | Medium | `to_json` in `kode-diagnostics` | agent | `kode.diagnostics.v1`; `kode project`/`doc --format=json` | parallel | Open |
| PR-10 | Tooling | No MCP interface | Low | none | agent | `kode mcp` wraps the stable JSON commands; no AI dependency | parallel | Open |
| PR-11 | Concurrency | Every task is a thread; no cancellation, scopes or shared classes | Medium | spec 12 | agent | Structured scopes, cancellation, bounded channels | 3 | Open |
| PR-12 | Debug | No DWARF, backtraces or coverage | Medium | STATUS | agent | Line tables; a caught error names the line | 1/parallel | Open |
| PR-13 | FFI | No C FFI ownership boundary | Medium | STATUS | maintainer | `unsafe extern` with borrow/move/out contracts | later | Open |
| PR-14 | Platform | Windows pack never run natively | Medium | `docs/reference/platforms.md` | maintainer | A recorded native run; pack marked verified | release | Open |
| PR-15 | Docs | Binary-size claim stale; `MEMORY_SAFETY_AUDIT.md` predates `weak`/CAS; benchmark report older than the tree | Low | §1, §2 | agent | Numbers regenerated; audit status corrected | 1 | Open |
| PR-16 | Self-host | Front end only; no code generator; Stage 2 absent | Medium | `selfhost.sh all` | agent | Stage 2 builds itself and passes conformance | S6 | Open |
| PR-17 | Architecture | No compile-time ownership/borrow model | High | audit §10-11 | maintainer | S1-S5 gates (§4 of the plan) | 2-3 | Open (proposal) |
| PR-18 | Tooling | No agent end-to-end test | Medium | none | agent | A sample project is checked, built, tested and diagnosed via JSON/LSP | parallel | Open |

Notes:

- The earlier audit's M4 (`weak`) and M5 (retain race) are **closed**: `weak` is
  implemented and retain/release/weak use compare-and-swap loops.
- M2/M3 (64-field leak, 65-field panic) are **closed by the scalable descriptor (PR-02)**.

---

## 4. Phase 1 scope (S0) — do not start until approved

Goal: fix correctness risks without changing normal language semantics. **No
change to the default memory model or arithmetic semantics.**

| # | Work | Issue | Acceptance |
| --- | --- | --- | --- |
| 1 | Scalable reference descriptor (bitset/bytes) replacing the `i64` mask; remove the 63-field cap | PR-02 | 62/63/64/65 and 1,000-field programs run and leak zero; no shift panic |
| 2 | ABI validation covers class base, weak fields, list and map; reject incompatible archives | PR-01 | The `fa2ca52` archive is refused with a clear error; a matching archive still links; test fixture in CI |
| 3 | MIR ownership verifier (states and retain/release balance) | PR-03 | A seeded imbalance fails before LLVM; the full suite is unchanged |
| 4 | ASan, UBSan, LSan, TSan jobs | PR-04 | Jobs green; a seeded use-after-free/race is caught |
| 5 | Fuzzing for lexer, parser, diagnostics, MIR verifier | PR-05 | Timed fuzz runs are clean; the corpus is checked in |
| 6 | Stress tests: weak, strong cycles, concurrent RC, malformed programs | PR-06, PR-02 | Deterministic pass; leaks reported as expected |
| 7 | Correct binary-size and benchmark documentation; rerun benchmarks; mark the audit as historical | PR-15 | Numbers match a fresh run at the release commit |

**Phase 1 exit gate:** every existing test passes; the boundary tests pass; an
incompatible runtime archive is rejected; sanitizers and fuzzing are green; and
the default semantics of a passing program do not change.

---

## 5. Decisions needed before Phase 1

1. **Reference descriptor shape.** Inline `u128` (up to 128 fields) first, or a
   full bitset from the start? Recommendation: a length-prefixed bitset after
   the object header, with an inline fast path for ≤64 fields. This changes the
   object layout, so it travels with an ABI bump.
2. **ABI marker scheme.** Recommendation: `LAYOUT_TAG` gains `obj=`, `weak=`,
   `list=`, `map=` keys and a `layout=` version; every mismatch is a hard error,
   even if only one offset changes.
3. **Sanitizer matrix.** Recommendation: ASan+LSan+UBSan on Linux x86-64, TSan
   on Linux x86-64; macOS runs UBSan. Windows stays out of scope for Phase 1.
4. **Fuzzing budget.** Recommendation: a short per-PR smoke run and a longer
   nightly run; no fuzz target in the release path.
5. **`E0237` retired.** PR-02 removed the cap; classes and enum payloads support
   up to 65535 slots (ADR 0050).

---

## 6. Working rules for every phase

- One technical change per branch and pull request.
- Every semantic change needs an ADR; every layout change bumps the ABI marker.
- No performance or safety claim without a reproducible command.
- Do not remove legacy behaviour before the migration tests pass.
- Do not merge a stage because it compiles; merge it because its gate is green.
