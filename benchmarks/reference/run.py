#!/usr/bin/env python3
"""Isolated Reference-to-Kode benchmark runner.

Correctness validation runs before any timed measurement. Timed runs use
whole-process wall time, optional peak RSS from /usr/bin/time, and store raw
per-run samples in JSON. Small-size expected outputs are the Reference oracle in
expected/small/*.out; larger sizes are checked for cross-implementation
agreement because no local Reference compiler was used to produce larger oracles.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
KODE_DIR = HERE / "kode"
CPP_DIR = HERE / "cpp"
RUST_DIR = HERE / "rust"
EXPECTED_DIR = HERE / "expected" / "small"

# Files: manifest from Reference bench/run_bench.py. `param` is the benchmark's
# main size parameter. Kode particles is unsupported for exact checksums
# because Kode has no f32 type and its f64 adaptation differs by one.
BENCHMARKS = [
    dict(name="sum", param="N", sizes=[1000000, 16000000, 128000000],
         kode=True, cpp_variant=0, rust="sum.rs"),
    dict(name="push", param="N", sizes=[1000000, 16000000, 64000000],
         kode=True, cpp_variant=0, rust="push.rs"),
    dict(name="strlist", param="N", sizes=[200000, 2000000, 8000000],
         kode=True, cpp_variant=0, rust="strlist.rs"),
    dict(name="records", param="N", sizes=[500000, 4000000, 16000000],
         kode=True, cpp_variant=1, rust="records.rs"),
    dict(name="tree", param="depth", sizes=[16, 20, 24],
         kode=True, cpp_variant=0, rust="tree.rs"),
    dict(name="interp", param="depth", sizes=[16, 20, 24],
         kode=True, cpp_variant=0, rust="interp.rs"),
    dict(name="graph", param="V", sizes=[100000, 500000, 2000000],
         kode=True, cpp_variant=1, rust="graph.rs"),
    dict(name="words", param="N", sizes=[500000, 4000000, 16000000],
         kode=True, cpp_variant=0, rust="words.rs"),
    dict(name="particles", param="N", sizes=[100000, 1000000, 4000000],
         kode=False, cpp_variant=0, rust="particles.rs",
         kode_skip="Kode has no f32; adapted f64 run differs by one in checksum"),
    dict(name="sexp", param="N", sizes=[20000, 100000, 300000],
         kode=True, cpp_variant=1, rust="sexp.rs"),
    dict(name="lru", param="N", sizes=[2000000, 8000000, 32000000],
         kode=True, cpp_variant=1, rust="lru.rs"),
    dict(name="scene", param="depth", sizes=[12, 14, 16],
         kode=True, cpp_variant=0, rust="scene.rs"),
    dict(name="calc", param="N", sizes=[100000, 400000, 1600000],
         kode=True, cpp_variant=1, rust="calc.rs"),
    dict(name="bintrees", param="depth", sizes=[15, 17, 19],
         kode=True, cpp_variant=1, rust="bintrees.rs"),
    dict(name="respond", param="N", sizes=[100000, 400000, 1600000],
         kode=True, cpp_variant=0, rust="respond.rs"),
    dict(name="blur", param="W", sizes=[1024, 2048, 8192],
         kode=True, cpp_variant=0, rust="blur.rs"),
]

KODE_N = re.compile(r"^(\s*(?:const\s+)?\w+\s*=\s*)(\d+)(\s*//\s*BENCH_N.*)$")
RUST_N = re.compile(r"^(\s*const\s+\w+\s*:\s*\w+\s*=\s*)(\d+)(\s*;.*//\s*BENCH_N.*)$")


def rewrite_size(src: Path, dst: Path, size: int, pattern: re.Pattern) -> bool:
    hit = False
    out = []
    for line in src.read_text().split("\n"):
        m = pattern.match(line) if not hit else None
        if m:
            hit = True
            out.append(f"{m.group(1)}{size}{m.group(3)}")
        else:
            out.append(line)
    if not hit:
        return False
    dst.write_text("\n".join(out))
    return True


def run_ok(cmd, timeout):
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        return p.returncode == 0, p.stdout, p.stderr
    except subprocess.TimeoutExpired:
        return False, "", "timeout"
    except OSError as exc:
        return False, "", str(exc)


def build_row(lang, bench, size, build_root, kode_bin, timeout):
    name = bench["name"]
    tag = f"{name}-{size}"
    d = build_root / lang / tag
    d.mkdir(parents=True, exist_ok=True)
    exe = d / name
    if lang == "kode":
        src = KODE_DIR / f"{name}.kode"
        dst = d / f"{name}.kode"
        shutil.copy2(KODE_DIR / "common.kode", d / "common.kode")
        if not rewrite_size(src, dst, size, KODE_N):
            return None, None, "no // BENCH_N marker"
        cmd = [str(kode_bin), "build", str(dst), "-o", str(exe), "--release"]
    elif lang == "cpp":
        src = CPP_DIR / f"{name}.cpp"
        cmd = ["clang++", "-O2", "-std=c++17",
               f"-DVARIANT={bench['cpp_variant']}", f"-DBENCH_N={size}",
               "-I", str(CPP_DIR), str(src), "-o", str(exe)]
    else:
        src = RUST_DIR / bench["rust"]
        dst = d / "main.rs"
        shutil.copy2(RUST_DIR / "bench.rs", d / "bench.rs")
        if not rewrite_size(src, dst, size, RUST_N):
            return None, None, "no // BENCH_N marker"
        cmd = ["rustc", "--edition=2021", "-O", "-C", "codegen-units=1",
               str(dst), "-o", str(exe)]
    t0 = time.perf_counter()
    ok, out, err = run_ok(cmd, timeout)
    elapsed = time.perf_counter() - t0
    if not ok or not exe.exists():
        return None, elapsed, (err or out)[-1000:].strip() or "build failed"
    return exe, elapsed, ""


def run_plain(exe, timeout):
    t0 = time.perf_counter()
    try:
        p = subprocess.run([str(exe)], capture_output=True, text=True, timeout=timeout)
        elapsed = time.perf_counter() - t0
        return p.returncode, p.stdout, p.stderr, elapsed
    except subprocess.TimeoutExpired:
        return -1, "", "timeout", time.perf_counter() - t0
    except OSError as exc:
        return -1, "", str(exc), time.perf_counter() - t0


def run_measured(exe, timeout):
    """Return (returncode, stdout, stderr, wall_s, peak_rss_bytes or None)."""
    use_time = Path("/usr/bin/time").exists()
    if not use_time:
        rc, out, err, wall = run_plain(exe, timeout)
        return rc, out, err, wall, None
    flag = "-l" if sys.platform == "darwin" else "-v"
    cmd = ["/usr/bin/time", flag, str(exe)]
    t0 = time.perf_counter()
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
        wall = time.perf_counter() - t0
    except subprocess.TimeoutExpired:
        return -1, "", "timeout", time.perf_counter() - t0, None
    except OSError as exc:
        return -1, "", str(exc), time.perf_counter() - t0, None
    peak = None
    if sys.platform == "darwin":
        m = re.search(r"(\d+)\s+maximum resident set size", p.stderr)
        if m:
            peak = int(m.group(1))
    else:
        m = re.search(r"Maximum resident set size \(kbytes\):\s*(\d+)", p.stderr)
        if m:
            peak = int(m.group(1)) * 1024
    # The program's own stderr is mixed with time's report on stderr; stdout is clean.
    return p.returncode, p.stdout, p.stderr, wall, peak


def tool_version(cmd):
    ok, out, err = run_ok(cmd, 10)
    return (out or err).strip().splitlines()[0] if (out or err).strip() else "unknown"


def summarize(vals):
    return dict(
        median_s=statistics.median(vals),
        min_s=min(vals),
        max_s=max(vals),
        stdev_s=statistics.stdev(vals) if len(vals) > 1 else 0.0,
        mean_s=statistics.mean(vals),
    )


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--only", default="", help="comma-separated benchmark names")
    ap.add_argument("--sizes", default="small", choices=["small", "medium", "large", "all"])
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--warmups", type=int, default=1)
    ap.add_argument("--timeout", type=int, default=180, help="seconds per build or run")
    ap.add_argument("--kode", default=str(REPO / "target" / "release" / "kode"))
    ap.add_argument("--json", default=str(HERE / "results" / "latest.json"))
    ap.add_argument("--keep-build", action="store_true")
    ap.add_argument("--list", action="store_true")
    args = ap.parse_args()

    if args.list:
        for b in BENCHMARKS:
            print(f"{b['name']:10} {b['param']:5} sizes={b['sizes']} cpp_variant={b['cpp_variant']} rust={b['rust']}")
        return 0
    only = {s.strip() for s in args.only.split(",") if s.strip()}
    selected = [b for b in BENCHMARKS if not only or b["name"] in only]
    size_index = {"small": 0, "medium": 1, "large": 2}
    indices = [0, 1, 2] if args.sizes == "all" else [size_index[args.sizes]]
    kode_bin = Path(args.kode)
    if not kode_bin.exists():
        found = shutil.which("kode")
        if not found:
            print(f"kode binary not found at {kode_bin} or in PATH", file=sys.stderr)
            return 2
        kode_bin = Path(found)

    build_root = Path(tempfile.mkdtemp(prefix="kode-reference-bench-"))
    rows = []
    meta = {
        "timestamp": datetime.now(timezone.utc).isoformat(),
        "host": platform.platform(),
        "machine": platform.machine(),
        "python": platform.python_version(),
        "kode": tool_version([str(kode_bin), "--version"]),
        "clang": tool_version(["clang++", "--version"]),
        "rustc": tool_version(["rustc", "--version"]),
        "sizes": args.sizes,
        "reps": args.reps,
        "warmups": args.warmups,
        "measure_note": "whole-process wall time; peak RSS from /usr/bin/time; correctness checked before timing",
    }
    try:
        for bench in selected:
            name = bench["name"]
            for idx in indices:
                size = bench["sizes"][idx]
                expected = None
                if idx == 0 and (EXPECTED_DIR / f"{name}.out").exists():
                    expected = (EXPECTED_DIR / f"{name}.out").read_text()
                built = {}
                for lang in ("kode", "cpp", "rust"):
                    if lang == "kode" and not bench["kode"]:
                        rows.append(dict(
                            benchmark=name, language=lang, size=size, param=bench["param"],
                            status="skipped", reason=bench.get("kode_skip", "unsupported")))
                        continue
                    exe, compile_s, err = build_row(lang, bench, size, build_root, kode_bin, args.timeout)
                    if exe is None:
                        rows.append(dict(
                            benchmark=name, language=lang, size=size, param=bench["param"],
                            status="build_failed", error=err, compile_time_s=compile_s))
                        print(f"{name:10} {lang:5} {size}: BUILD FAILED ({err[:120]})", flush=True)
                        continue
                    built[lang] = (exe, compile_s)
                # Correctness validation before timing.
                outputs = {}
                for lang, (exe, compile_s) in built.items():
                    rc, out, err, wall = run_plain(exe, args.timeout)
                    row_base = dict(
                        benchmark=name, language=lang, size=size, param=bench["param"],
                        compile_time_s=compile_s, binary_size_bytes=exe.stat().st_size)
                    if rc != 0:
                        rows.append(dict(**row_base, status="runtime_failed", exit_code=rc,
                                         error=err[-500:].strip()))
                        print(f"{name:10} {lang:5} {size}: RUNTIME FAILED rc={rc}", flush=True)
                        continue
                    outputs[lang] = out
                    row_base["_exe"] = exe
                    row_base["_out"] = out
                    built[lang] = (row_base, compile_s)
                if expected is not None:
                    canonical = expected
                    oracle = "reference-small-oracle"
                else:
                    canonical = next(iter(outputs.values()), None)
                    oracle = "cross-language-agreement"
                if canonical is None:
                    continue
                for lang, value in list(built.items()):
                    if isinstance(value, tuple) and isinstance(value[0], dict):
                        row_base, _ = value
                        out = outputs.get(lang)
                        exe = row_base.pop("_exe")
                        row_base.pop("_out", None)
                        if out != canonical:
                            row_base.update(
                                status="checksum_mismatch",
                                correctness=dict(passed=False, oracle=oracle,
                                                 expected_sha256=hashlib.sha256(canonical.encode()).hexdigest(),
                                                 actual_sha256=hashlib.sha256((out or "").encode()).hexdigest(),
                                                 expected=canonical[:300], actual=(out or "")[:300]))
                            rows.append(row_base)
                            print(f"{name:10} {lang:5} {size}: CHECKSUM MISMATCH", flush=True)
                            continue
                        # Timings only after correctness is established.
                        run_ok_validation = True
                        for _ in range(args.warmups):
                            rc, out2, err2, wall2, peak2 = run_measured(exe, args.timeout)
                            if rc != 0 or out2 != canonical:
                                run_ok_validation = False
                                break
                        times, peaks = [], []
                        if run_ok_validation:
                            for _ in range(args.reps):
                                rc, out2, err2, wall2, peak2 = run_measured(exe, args.timeout)
                                if rc != 0 or out2 != canonical:
                                    run_ok_validation = False
                                    break
                                times.append(wall2)
                                if peak2 is not None:
                                    peaks.append(peak2)
                        if not run_ok_validation or not times:
                            row_base.update(status="timing_failed",
                                            correctness=dict(passed=True, oracle=oracle))
                            rows.append(row_base)
                            print(f"{name:10} {lang:5} {size}: TIMING FAILED", flush=True)
                            continue
                        stats = summarize(times)
                        peak = max(peaks) if peaks else None
                        row_base.update(
                            status="ok",
                            correctness=dict(passed=True, oracle=oracle,
                                             expected_sha256=hashlib.sha256(canonical.encode()).hexdigest()),
                            warmups=args.warmups, reps=args.reps,
                            wall_times_s=times, peak_rss_bytes=peak,
                            **stats,
                            median_ms=stats["median_s"] * 1000.0,
                            param_units_per_s=(size / stats["median_s"]) if stats["median_s"] > 0 else None,
                            seconds_per_unit=(stats["median_s"] / size) if size else None,
                        )
                        rows.append(row_base)
                        print(f"{name:10} {lang:5} {size}: OK median={row_base['median_ms']:.2f}ms "
                              f"min={row_base['min_s']*1000:.2f}ms max={row_base['max_s']*1000:.2f}ms "
                              f"rss={peak} compile={row_base['compile_time_s']:.2f}s "
                              f"bin={row_base['binary_size_bytes']}B", flush=True)
    finally:
        if args.keep_build:
            print(f"build root kept at {build_root}", file=sys.stderr)
        else:
            shutil.rmtree(build_root, ignore_errors=True)

    out_path = Path(args.json)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(dict(meta=meta, rows=rows), indent=2) + "\n")
    print(f"raw results: {out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
