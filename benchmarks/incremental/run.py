#!/usr/bin/env python3
"""Cold/warm/incremental benchmark for Kode's incremental compiler caches.

Generates a synthetic project with a deep import chain (120 modules, 20
functions each = 2,400 functions) plus 10 test files that each import the tail
of the chain, then measures:

* `kode check`: cold, warm replay, one-body edit (selective checking)
* `kode build`: cold, warm replay, one-body edit (function-object cache)
* `kode test`: cold, warm replay, one-test edit (selective test cache)
* full `--no-cache check` as a baseline

Run from the repository root after `cargo build --release -p kode-cli`:

    python3 benchmarks/incremental/run.py

Environment: KODE_BIN (compiler path), RUNS (samples for warm/edit, default 5),
COLD_RUNS (samples for cold, default 3), MODULES (default 120), FUNCS (20),
TESTS (default 10), WORK (workspace folder under the system temp directory).
"""

from __future__ import annotations

import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
KODE = Path(os.environ.get("KODE_BIN", ROOT / "target" / "release" / "kode"))
RUNS = int(os.environ.get("RUNS", "5"))
COLD_RUNS = int(os.environ.get("COLD_RUNS", "3"))
NO_CACHE_RUNS = int(os.environ.get("NO_CACHE_RUNS", "3"))
MODULES = int(os.environ.get("MODULES", "120"))
FUNCS = int(os.environ.get("FUNCS", "20"))
TESTS = int(os.environ.get("TESTS", "10"))


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def generate(work: Path) -> None:
    if work.exists():
        shutil.rmtree(work)
    (work / "src").mkdir(parents=True)
    (work / "tests").mkdir(parents=True)
    (work / "out").mkdir(parents=True)
    for i in range(MODULES):
        lines = []
        if i > 0:
            lines.append(f'import "./m{i - 1:03d}.kode"')
            lines.append("")
        lines.append(f"pub fn step_{i:03d}(x: int) -> int {{")
        if i > 0:
            lines.append(f"    return step_{i - 1:03d}(x) + 1")
        else:
            lines.append("    return x + 1")
        lines.append("}")
        for j in range(FUNCS):
            lines.append("")
            lines.append(f"pub fn fn_{i:03d}_{j:02d}(x: int) -> int {{")
            lines.append(f"    return x + {j}")
            lines.append("}")
        write(work / "src" / f"m{i:03d}.kode", "\n".join(lines) + "\n")
    write(
        work / "main.kode",
        f'import "./src/m{MODULES - 1:03d}.kode"\n'
        f"print(step_{MODULES - 1:03d}(0))\n"
        f"print(fn_{MODULES - 1:03d}_{FUNCS - 1:02d}(1))\n",
    )
    for t in range(TESTS):
        write(
            work / "tests" / f"t{t:02d}.kode",
            f'import "../src/m{MODULES - 1:03d}.kode"\n'
            f'test "t{t}" {{\n'
            f"    assert(step_{MODULES - 1:03d}(0) > {t})\n"
            "}\n",
        )


def run(cmd: list[str], cwd: Path, cache: Path | None = None) -> float:
    env = os.environ.copy()
    env.pop("KODE_INCREMENTAL_CACHE", None)
    env.pop("KODE_LLVM_KEEP_IR", None)
    env.pop("KODE_LINK_MAP", None)
    env.pop("KODE_SANITIZE", None)
    env.pop("KODE_RT_LIB", None)
    if cache is not None:
        env["KODE_INCREMENTAL_CACHE"] = str(cache)
    start = time.perf_counter()
    result = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, timeout=600)
    elapsed = (time.perf_counter() - start) * 1000.0
    if result.returncode != 0:
        sys.stderr.write(result.stdout.decode(errors="replace"))
        sys.stderr.write(result.stderr.decode(errors="replace"))
        raise RuntimeError(f"command failed ({result.returncode}): {' '.join(cmd)}")
    return elapsed


def sample(fn, n: int) -> float:
    values = [fn() for _ in range(n)]
    return statistics.median(values)


def toggle(path: Path, old: str, new: str) -> None:
    text = path.read_text(encoding="utf-8")
    if old not in text:
        raise RuntimeError(f"expected {old!r} in {path}")
    path.write_text(text.replace(old, new, 1), encoding="utf-8")


def main() -> None:
    if not KODE.is_file():
        sys.exit(f"missing compiler: {KODE} (run cargo build --release -p kode-cli)")
    base = Path(
        os.environ.get(
            "WORK", Path(tempfile.gettempdir()) / "kode-incremental-benchmark"
        )
    )
    generate(base)
    check_cache = base / ".cache-check"
    build_cache = base / ".cache-build"
    test_cache = base / ".cache-test"

    rows: list[tuple[str, float, str]] = []

    def cold_check() -> float:
        if check_cache.exists():
            shutil.rmtree(check_cache)
        return run([str(KODE), "check", "main.kode"], base, check_cache)

    check_cold = sample(cold_check, COLD_RUNS)
    check_warm = sample(
        lambda: run([str(KODE), "check", "main.kode"], base, check_cache), RUNS
    )
    m60 = base / "src" / "m060.kode"
    orig = m60.read_text(encoding="utf-8")
    old_body = "pub fn fn_060_00(x: int) -> int {\n    return x + 0\n}"
    new_body = "pub fn fn_060_00(x: int) -> int {\n    return x + 5\n}"
    state = {"v": 0}

    def edit_check() -> float:
        if state["v"] % 2 == 0:
            toggle(m60, old_body, new_body)
        else:
            toggle(m60, new_body, old_body)
        state["v"] += 1
        return run([str(KODE), "check", "main.kode"], base, check_cache)

    check_edit = sample(edit_check, RUNS)
    m60.write_text(orig, encoding="utf-8")
    check_nocache = sample(
        lambda: run([str(KODE), "--no-cache", "check", "main.kode"], base),
        NO_CACHE_RUNS,
    )
    rows += [
        ("check cold", check_cold, "empty cache"),
        ("check warm", check_warm, "unchanged graph replay"),
        ("check one-body edit", check_edit, "selective check"),
        ("check --no-cache", check_nocache, "baseline full check"),
    ]

    def cold_build() -> float:
        if build_cache.exists():
            shutil.rmtree(build_cache)
        return run(
            [str(KODE), "build", "main.kode", "-o", "out/prog"], base, build_cache
        )

    build_cold = sample(cold_build, COLD_RUNS)
    build_warm = sample(
        lambda: run(
            [str(KODE), "build", "main.kode", "-o", "out/prog"], base, build_cache
        ),
        RUNS,
    )
    state["v"] = 0

    def edit_build() -> float:
        if state["v"] % 2 == 0:
            toggle(m60, old_body, new_body)
        else:
            toggle(m60, new_body, old_body)
        state["v"] += 1
        return run(
            [str(KODE), "build", "main.kode", "-o", "out/prog"], base, build_cache
        )

    build_edit = sample(edit_build, RUNS)
    m60.write_text(orig, encoding="utf-8")
    build_nocache = sample(
        lambda: run(
            [str(KODE), "--no-cache", "build", "main.kode", "-o", "out/nc"], base
        ),
        NO_CACHE_RUNS,
    )
    rows += [
        ("build cold", build_cold, "empty cache"),
        ("build warm", build_warm, "cached executable"),
        ("build one-body edit", build_edit, "only the changed partial object"),
        ("build --no-cache", build_nocache, "baseline whole-module build"),
    ]

    def cold_test() -> float:
        if test_cache.exists():
            shutil.rmtree(test_cache)
        return run([str(KODE), "test", "tests"], base, test_cache)

    test_cold = sample(cold_test, COLD_RUNS)
    test_warm = sample(
        lambda: run([str(KODE), "test", "tests"], base, test_cache), RUNS
    )
    t0 = base / "tests" / "t00.kode"
    t0_orig = t0.read_text(encoding="utf-8")
    state["v"] = 0

    def edit_test() -> float:
        if state["v"] % 2 == 0:
            toggle(t0, "step_119(0) > 0", "step_119(0) >= 0")
        else:
            toggle(t0, "step_119(0) >= 0", "step_119(0) > 0")
        state["v"] += 1
        return run([str(KODE), "test", "tests"], base, test_cache)

    test_edit = sample(edit_test, RUNS)
    t0.write_text(t0_orig, encoding="utf-8")
    test_nocache = sample(
        lambda: run([str(KODE), "--no-cache", "test", "tests"], base), NO_CACHE_RUNS
    )
    rows += [
        ("test cold", test_cold, "empty cache"),
        ("test warm", test_warm, "all passing graphs replayed"),
        ("test one-file edit", test_edit, f"1 of {TESTS} test graphs rebuilt"),
        ("test --no-cache", test_nocache, "baseline full test run"),
    ]

    print(
        f"# Incremental compilation benchmark\n\n"
        f"- compiler: `{KODE}`\n"
        f"- host: {platform.system()} {platform.release()} / {platform.machine()}\n"
        f"- project: {MODULES} modules, {MODULES * FUNCS + MODULES} functions, {TESTS} test files\n"
        f"- samples: median of {RUNS} (cold: {COLD_RUNS}, --no-cache: {NO_CACHE_RUNS})\n\n"
        "| measurement | median (ms) | notes |\n"
        "|---|---:|---|\n"
    )
    for name, ms, note in rows:
        print(f"| {name} | {ms:.1f} | {note} |")
    print()


if __name__ == "__main__":
    main()
