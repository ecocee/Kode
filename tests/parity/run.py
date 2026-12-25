#!/usr/bin/env python3
"""Isolated Reference-to-Kode parity test groups.

These cases adapt themes from Reference's test directories (typing, errors,
runtime, memory, threads, optimizer, fuzzing, LSP, platform) to Kode's actual
language. Each case records pass, fail or skip. No existing Kode test or build
configuration is modified.
"""
from __future__ import annotations

import argparse
import json
import os
import platform
import random
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
CASES = HERE / "cases"
KODE = REPO / "target" / "release" / "kode"

GROUPS = [
    "compiler-typechecking",
    "runtime-errors",
    "memory-safety",
    "bounds-references",
    "concurrency-threads",
    "optimization-correctness",
    "differential-opt-levels",
    "fuzzing-stress",
    "simd",
    "lsp-tooling",
    "cross-platform",
]

# kind: run | compile-fail | run-fail | opt-matrix | cycle | fuzz-stress
#       | fuzz-targets | tooling-check | tooling-dumps | tooling-fmt
#       | tooling-explain | tooling-lsp | doctor | ci-matrix | skip
CASES_LIST = [
    dict(id="types_valid", group="compiler-typechecking", kind="run",
         src="types_valid.kode", expected="b a\n15\n", leak=True),
    dict(id="types_mismatch", group="compiler-typechecking", kind="compile-fail",
         src="types_mismatch.kode", error_codes=["E0203"]),
    dict(id="types_unknown_var", group="compiler-typechecking", kind="compile-fail",
         src="types_unknown_var.kode", error_codes=["E0201"]),
    dict(id="runtime_throw", group="runtime-errors", kind="run",
         src="runtime_throw.kode", expected="missing 404\n42\n", leak=True),
    dict(id="runtime_divzero", group="runtime-errors", kind="run-fail",
         src="runtime_divzero.kode"),
    dict(id="memory_alloc", group="memory-safety", kind="run",
         src="memory_alloc.kode", expected="2000 201 127 1999000\n", leak=True),
    dict(id="memory_cycle", group="memory-safety", kind="cycle",
         src="memory_cycle.kode"),
    dict(id="bounds_valid", group="bounds-references", kind="run",
         src="bounds_valid.kode", expected="10 30 1 3 97 98\n", leak=True),
    dict(id="bounds_list_oob", group="bounds-references", kind="run-fail",
         src="bounds_list_oob.kode"),
    dict(id="bounds_bytes_oob", group="bounds-references", kind="run-fail",
         src="bounds_bytes_oob.kode"),
    dict(id="threads_channels", group="concurrency-threads", kind="run",
         src="threads_channels.kode", expected="finished\n84\n", leak=True),
    dict(id="channels_closed", group="concurrency-threads", kind="run",
         src="channels_closed.kode", expected="7\nclosed\n", leak=True),
    dict(id="opt_loops_recursion", group="optimization-correctness", kind="opt-matrix",
         src="opt_loops_recursion.kode", expected="300 14903 2\n"),
    dict(id="diff_arith", group="differential-opt-levels", kind="opt-matrix",
         src="diff_arith.kode",
         expected="-9223372036854775808 -1 -9223372036854775807 121932631112635269\n"
                  "6214504 1073741823\n-41368\n"),
    dict(id="fuzz_stress_mutations", group="fuzzing-stress", kind="fuzz-stress",
         src="fuzz_stress_seed.kode"),
    dict(id="fuzz_targets_present", group="fuzzing-stress", kind="fuzz-targets"),
    dict(id="fuzz_cargo_fuzz", group="fuzzing-stress", kind="skip",
         reason="cargo-fuzz is not installed in this local environment; deterministic compiler stress was run instead"),
    dict(id="simd_unsupported", group="simd", kind="skip",
         reason="Kode has no SIMD language feature or API; Reference SIMD tests cannot be adapted"),
    dict(id="tooling_check_json", group="lsp-tooling", kind="tooling-check",
         src="tooling_valid.kode", invalid="tooling_invalid.kode"),
    dict(id="tooling_dumps", group="lsp-tooling", kind="tooling-dumps",
         src="tooling_valid.kode"),
    dict(id="tooling_fmt", group="lsp-tooling", kind="tooling-fmt",
         src="tooling_valid.kode"),
    dict(id="tooling_explain", group="lsp-tooling", kind="tooling-explain"),
    dict(id="tooling_lsp_e2e", group="lsp-tooling", kind="tooling-lsp"),
    dict(id="platform_local", group="cross-platform", kind="run",
         src="platform_local.kode", expected="3 a c\n9\n", leak=True),
    dict(id="platform_doctor", group="cross-platform", kind="doctor"),
    dict(id="platform_ci_matrix", group="cross-platform", kind="ci-matrix"),
    dict(id="platform_linux_runtime", group="cross-platform", kind="skip",
         reason=f"Linux runtime cannot be verified on this host ({platform.system().lower()} {platform.machine()})"),
    dict(id="platform_windows_runtime", group="cross-platform", kind="skip",
         reason=f"Windows runtime cannot be verified on this host ({platform.system().lower()} {platform.machine()})"),
]


def run(cmd, timeout=60, env=None, input_text=None):
    return subprocess.run(cmd, capture_output=True, text=True, timeout=timeout,
                          env=env, input=input_text)


def build(src, out, kode, flags=()):
    return run([str(kode), "build", str(src), "-o", str(out), *flags], timeout=120)


def run_case(case, tmp, kode):
    kind = case["kind"]
    if kind == "skip":
        return dict(status="skip", reason=case["reason"])
    src = CASES / case["src"] if "src" in case else None
    if kind in ("run", "run-fail", "opt-matrix", "cycle"):
        exe = tmp / (case["id"] + ".bin")
    if kind == "run":
        b = build(src, exe, kode)
        if b.returncode != 0:
            return dict(status="fail", reason="build failed", stderr=b.stderr[-500:])
        env = os.environ.copy()
        if case.get("leak"):
            env["KODE_LEAK_CHECK"] = "1"
        p = run([str(exe)], timeout=30, env=env)
        if p.returncode != 0:
            return dict(status="fail", reason=f"exit {p.returncode}", stderr=p.stderr[-500:])
        if p.stdout != case["expected"]:
            return dict(status="fail", reason="output mismatch", expected=case["expected"], actual=p.stdout)
        if p.stderr.strip():
            return dict(status="fail", reason="unexpected stderr", stderr=p.stderr[-500:])
        return dict(status="pass", stdout=p.stdout, stderr=p.stderr)
    if kind == "run-fail":
        b = build(src, exe, kode)
        if b.returncode != 0:
            return dict(status="fail", reason="expected runtime failure but build failed", stderr=b.stderr[-500:])
        try:
            p = run([str(exe)], timeout=30)
        except subprocess.TimeoutExpired:
            return dict(status="fail", reason="timeout instead of runtime error")
        if p.returncode == 0:
            return dict(status="fail", reason="expected non-zero runtime error but exited 0", stdout=p.stdout)
        return dict(status="pass", exit_code=p.returncode, stderr=p.stderr[-300:])
    if kind == "cycle":
        b = build(src, exe, kode)
        if b.returncode != 0:
            return dict(status="fail", reason="build failed", stderr=b.stderr[-500:])
        env = os.environ.copy()
        env["KODE_LEAK_CHECK"] = "1"
        p_default = run([str(exe)], timeout=30, env=env)
        env2 = env.copy()
        env2["KODE_CYCLE_COLLECT"] = "1"
        p_collect = run([str(exe)], timeout=30, env=env2)
        ok_default = (p_default.returncode == 3 and p_default.stdout == "a b\n"
                      and "memory leak: 2 object(s)" in p_default.stderr)
        ok_collect = (p_collect.returncode == 0 and p_collect.stdout == "a b\n"
                      and not p_collect.stderr.strip())
        if not (ok_default and ok_collect):
            return dict(status="fail", reason="cycle leak/collector behavior mismatch",
                        default=dict(rc=p_default.returncode, stdout=p_default.stdout, stderr=p_default.stderr[-300:]),
                        collect=dict(rc=p_collect.returncode, stdout=p_collect.stdout, stderr=p_collect.stderr[-300:]))
        return dict(status="pass", default_exit=3, collect_exit=0)
    if kind == "opt-matrix":
        modes = [("opt-none", ["--opt=none"]), ("debug", ["--debug"]), ("release", ["--release"])]
        details = {}
        for label, flags in modes:
            exe_m = tmp / f"{case['id']}-{label}.bin"
            b = build(src, exe_m, kode, flags)
            if b.returncode != 0:
                return dict(status="fail", reason=f"{label} build failed", stderr=b.stderr[-500:])
            env = os.environ.copy()
            env["KODE_LEAK_CHECK"] = "1"
            try:
                p = run([str(exe_m)], timeout=30, env=env)
            except subprocess.TimeoutExpired:
                return dict(status="fail", reason=f"{label} timeout")
            details[label] = dict(exit_code=p.returncode, stdout=p.stdout, stderr=p.stderr[-300:])
            if p.returncode != 0:
                return dict(status="fail", reason=f"{label} exit {p.returncode}", details=details)
            if p.stdout != case["expected"]:
                return dict(status="fail", reason=f"{label} output mismatch",
                            expected=case["expected"], actual=p.stdout, details=details)
        return dict(status="pass", details=details)
    if kind == "compile-fail":
        p = run([str(kode), "check", str(src), "--format=json"], timeout=30)
        if p.returncode == 0:
            return dict(status="fail", reason="compiler accepted invalid program")
        try:
            diags = json.loads(p.stdout) if p.stdout.strip() else []
        except json.JSONDecodeError:
            return dict(status="fail", reason="check --format=json did not return JSON", stdout=p.stdout[:300])
        codes = [d.get("code") for d in diags if isinstance(d, dict)]
        missing = [c for c in case["error_codes"] if c not in codes]
        if missing:
            return dict(status="fail", reason=f"missing expected error codes {missing}", codes=codes)
        return dict(status="pass", codes=codes)
    if kind == "fuzz-stress":
        seed_text = src.read_text()
        rng = random.Random(20261223)
        crashes, timeouts, checked = [], [], 0
        mutations = [seed_text]
        for _ in range(39):
            s = seed_text
            op = rng.randrange(6)
            if op == 0 and len(s) > 1:
                s = s[:rng.randrange(1, len(s))]
            elif op == 1 and len(s) > 1:
                i = rng.randrange(len(s)); s = s[:i] + rng.choice("{}()[]!;?@#$\x01") + s[i+1:]
            elif op == 2:
                i = rng.randrange(len(s) + 1); s = s[:i] + rng.choice(["fn ", "if ", "=>", "???", "\\"]) + s[i:]
            elif op == 3:
                lines = s.split("\n"); i = rng.randrange(len(lines)); lines.insert(i, lines[rng.randrange(len(lines))]); s = "\n".join(lines)
            elif op == 4 and len(s) > 10:
                i = rng.randrange(len(s) - 5); s = s[:i] + s[i + rng.randrange(1, 5):]
            else:
                s = s.replace("int", rng.choice(["int", "strng", "?", "None"]), 1)
            mutations.append(s)
        for idx, text in enumerate(mutations):
            f = tmp / f"fuzz_{idx}.kode"
            f.write_text(text)
            try:
                p = run([str(kode), "check", str(f), "--format=json"], timeout=10)
            except subprocess.TimeoutExpired:
                timeouts.append(idx)
                continue
            checked += 1
            if p.returncode < 0:
                crashes.append(dict(i=idx, rc=p.returncode))
            elif p.returncode not in (0, 1):
                crashes.append(dict(i=idx, rc=p.returncode))
            elif p.stdout.strip():
                try:
                    json.loads(p.stdout)
                except json.JSONDecodeError:
                    crashes.append(dict(i=idx, rc=p.returncode, bad_json=True))
        ok = not crashes and not timeouts and checked == len(mutations)
        return dict(status="pass" if ok else "fail",
                    checked=checked, crashes=crashes, timeouts=timeouts)
    if kind == "fuzz-targets":
        targets = sorted((REPO / "fuzz" / "fuzz_targets").glob("*.rs"))
        if len(targets) < 5:
            return dict(status="fail", reason=f"expected 5 fuzz targets, found {len(targets)}")
        return dict(status="pass", targets=[t.name for t in targets])
    if kind == "tooling-check":
        valid = CASES / case["src"]
        invalid = CASES / case["invalid"]
        p1 = run([str(kode), "check", str(valid), "--format=json"], timeout=30)
        p2 = run([str(kode), "check", str(invalid), "--format=json"], timeout=30)
        if p1.returncode != 0:
            return dict(status="fail", reason="valid file check failed", stdout=p1.stdout[:300], stderr=p1.stderr[-300:])
        if p2.returncode == 0:
            return dict(status="fail", reason="invalid file accepted")
        try:
            diags = json.loads(p2.stdout)
        except json.JSONDecodeError:
            return dict(status="fail", reason="invalid check output is not JSON", stdout=p2.stdout[:300])
        codes = [d.get("code") for d in diags if isinstance(d, dict)]
        if not any(c in codes for c in ("E0203", "E0201")):
            return dict(status="fail", reason="expected diagnostic code missing", codes=codes)
        return dict(status="pass", codes=codes)
    if kind == "tooling-dumps":
        src = CASES / case["src"]
        out = {}
        for sub in ("tokens", "ast", "mir"):
            p = run([str(kode), sub, str(src)], timeout=30)
            if p.returncode != 0 or not p.stdout.strip():
                return dict(status="fail", reason=f"kode {sub} failed", rc=p.returncode, stderr=p.stderr[-300:])
            out[sub] = len(p.stdout)
        return dict(status="pass", bytes=out)
    if kind == "tooling-fmt":
        dst = tmp / "fmt_test.kode"
        shutil.copy2(CASES / case["src"], dst)
        p1 = run([str(kode), "fmt", str(dst)], timeout=30)
        p2 = run([str(kode), "fmt", "--check", str(dst)], timeout=30)
        if p1.returncode != 0 or p2.returncode != 0:
            return dict(status="fail", reason="fmt or fmt --check failed", fmt=p1.stderr[-300:], check=p2.stderr[-300:])
        return dict(status="pass")
    if kind == "tooling-explain":
        p = run([str(kode), "explain", "E0203"], timeout=30)
        if p.returncode != 0 or "E0203" not in p.stdout:
            return dict(status="fail", reason="kode explain E0203 failed", rc=p.returncode, stdout=p.stdout[:300])
        return dict(status="pass", bytes=len(p.stdout))
    if kind == "tooling-lsp":
        uri = "file://" + str((tmp / "lsp_main.kode").resolve()).replace("\\", "/")
        msgs = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize",
             "params": {"processId": None, "rootUri": None, "capabilities": {}}},
            {"jsonrpc": "2.0", "method": "textDocument/didOpen",
             "params": {"textDocument": {"uri": uri, "languageId": "kode", "version": 1,
                                         "text": "x = 1\nprint(missing)\n"}}},
            {"jsonrpc": "2.0", "id": 2, "method": "shutdown", "params": None},
            {"jsonrpc": "2.0", "method": "exit", "params": None},
        ]
        payload = "".join(
            f"Content-Length: {len(m.encode())}\r\n\r\n{m}"
            for m in (json.dumps(msg) for msg in msgs)
        )
        try:
            p = run([str(kode), "lsp"], timeout=30, input_text=payload)
        except subprocess.TimeoutExpired:
            return dict(status="fail", reason="kode lsp timed out")
        if p.returncode != 0:
            return dict(status="fail", reason=f"kode lsp exit {p.returncode}", stderr=p.stderr[-500:])
        required = ["\"capabilities\"", "\"hoverProvider\":true",
                    "textDocument/publishDiagnostics", "E0201"]
        missing = [token for token in required if token not in p.stdout]
        if missing:
            return dict(status="fail", reason=f"missing LSP output {missing}", stdout=p.stdout[:500])
        # Every frame should be framed JSON. Kode emits LF-only separators.
        rest = p.stdout
        frames = 0
        while True:
            pos = rest.find("Content-Length: ")
            if pos < 0:
                break
            rest = rest[pos + len("Content-Length: "):]
            line_end = rest.find("\n")
            if line_end < 0:
                return dict(status="fail", reason="truncated LSP frame header")
            try:
                n = int(rest[:line_end].strip())
            except ValueError:
                return dict(status="fail", reason="bad Content-Length")
            after = rest[line_end + 1:]
            if after.startswith("\r\n"):
                after = after[2:]
            elif after.startswith("\n"):
                after = after[1:]
            raw = after.encode()
            if len(raw) < n:
                return dict(status="fail", reason="truncated LSP frame body")
            body = raw[:n].decode()
            try:
                json.loads(body)
            except json.JSONDecodeError:
                return dict(status="fail", reason="LSP frame is not JSON", body=body[:200])
            frames += 1
            rest = raw[n:].decode()
        return dict(status="pass", frames=frames, bytes=len(p.stdout))
    if kind == "doctor":
        p = run([str(kode), "doctor"], timeout=30)
        if p.returncode != 0:
            return dict(status="fail", reason=f"kode doctor exit {p.returncode}", stderr=p.stderr[-300:])
        return dict(status="pass", output=p.stdout[:300])
    if kind == "ci-matrix":
        ci = (REPO / ".github" / "workflows" / "ci.yml").read_text()
        missing = [t for t in ("windows", "macos", "ubuntu") if t not in ci.lower()]
        if missing:
            return dict(status="fail", reason=f"CI workflow missing {missing}")
        return dict(status="pass", note="CI workflow mentions linux, macOS and Windows")
    return dict(status="fail", reason=f"unknown case kind {kind}")


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--group", default="", help="comma-separated group names")
    ap.add_argument("--kode", default=str(KODE))
    ap.add_argument("--json", default=str(HERE / "results.json"))
    args = ap.parse_args()
    kode = Path(args.kode)
    if not kode.exists():
        found = shutil.which("kode")
        if not found:
            print(f"kode not found at {kode} or in PATH", file=sys.stderr)
            return 2
        kode = Path(found)
    selected_groups = {g.strip() for g in args.group.split(",") if g.strip()}
    rows = []
    tmp = Path(tempfile.mkdtemp(prefix="kode-reference-parity-"))
    try:
        for case in CASES_LIST:
            if selected_groups and case["group"] not in selected_groups:
                continue
            try:
                r = run_case(case, tmp, kode)
            except Exception as exc:  # report unexpected runner errors as failures
                r = dict(status="fail", reason=f"runner exception: {exc}")
            row = dict(id=case["id"], group=case["group"], kind=case["kind"], **r)
            rows.append(row)
            print(f"{case['group']:26} {case['id']:26} {row['status'].upper()}"
                  + (f" ({row.get('reason','')})" if row.get("reason") else ""), flush=True)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    summary = {}
    for g in GROUPS:
        gr = [r for r in rows if r["group"] == g]
        summary[g] = {s: sum(1 for r in gr if r["status"] == s) for s in ("pass", "fail", "skip")}
    out = dict(host=f"{platform.system().lower()} {platform.machine()}",
               kode=str(kode), summary=summary, cases=rows)
    out_path = Path(args.json)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(out, indent=2) + "\n")
    print("\nSUMMARY")
    for g in GROUPS:
        if selected_groups and g not in selected_groups:
            continue
        s = summary[g]
        print(f"  {g:26} pass={s['pass']} fail={s['fail']} skip={s['skip']}")
    total = {s: sum(1 for r in rows if r["status"] == s) for s in ("pass", "fail", "skip")}
    print(f"  TOTAL                      pass={total['pass']} fail={total['fail']} skip={total['skip']}")
    print(f"results: {out_path}")
    return 1 if total["fail"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
