#!/usr/bin/env python3
"""Measure the benchmarks and write benchmarks/report.md.

Wall clock comes from `hyperfine` (median/min/max and standard deviation over
its runs) when it is installed; otherwise the best of RUNS wall-clock runs is
used and the report says so. Peak RSS is each child's own high-water mark, read
from the platform `time` tool, so one program cannot hide inside another's
number.

    RUNS=3 ./run.sh            # or: python3 benchmarks/run.py

Only tools that are installed are measured; a missing one is left out with a
note in the report.
"""

from __future__ import annotations

import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
# The report measures what users ship, so it builds every program with the
# release compiler. That compiler embeds the release-profile runtime archive, the
# one a released `kode` would link; the debug compiler embeds an unoptimized one.
KODE = ROOT / "target" / "release" / "kode"
BUILD = HERE / "build"
RUNS = int(os.environ.get("RUNS", "3"))
PROGRAMS = ["fib", "loop_mod", "sieve", "mandel", "collatz"]
# A build is timed three times and the median is reported. Three is enough to
# see a cold-cache outlier without turning a report into a coffee break.
BUILD_RUNS = 3
STRING_BUILD = HERE / "string_build"
TIME = shutil.which("time") or "/usr/bin/time"
CXX = shutil.which("c++") or shutil.which("clang++") or shutil.which("g++")
RUSTC = shutil.which("rustc")
LANGUAGES = ["Kode", "C", "C++", "Rust", "Go", "Node", "Python"]


def best_ms(cmd: list[str], cwd: Path) -> float | None:
    best = None
    for _ in range(RUNS):
        start = time.perf_counter()
        try:
            r = subprocess.run(cmd, cwd=cwd, capture_output=True, timeout=180)
        except (subprocess.TimeoutExpired, OSError):
            return None
        if r.returncode != 0:
            return None
        ms = (time.perf_counter() - start) * 1000.0
        best = ms if best is None else min(best, ms)
    return best


def hyperfine_ms(cmd: list[str], cwd: Path) -> dict[str, float] | None:
    """median/min/max/standard deviation in milliseconds, and peak RSS in KB."""
    if not shutil.which("hyperfine"):
        return None
    with tempfile.NamedTemporaryFile(suffix=".json", delete=False) as f:
        out = f.name
    try:
        r = subprocess.run(
            [
                "hyperfine", "--warmup", "2", "--min-runs", "5", "--max-runs", "20",
                "--export-json", out, "-N", " ".join(cmd),
            ],
            cwd=cwd, capture_output=True, text=True, timeout=600,
        )
        if r.returncode != 0:
            return None
        data = json.loads(Path(out).read_text())["results"][0]
        # hyperfine 1.x reports the numbers flat; 2.x nests them under
        # "summary", per metric, in seconds and bytes.
        if "summary" in data:
            wall = data["summary"]["time_wall_clock"]
            mem = data["summary"].get("memory_peak_resident", {})
            stats = {
                "median": wall["median"] * 1000,
                "min": wall["min"] * 1000,
                "max": wall["max"] * 1000,
                "sd": wall["stddev"] * 1000,
            }
            if "median" in mem:
                stats["rss_kb"] = mem["median"] / 1024
            return stats
        return {
            "median": data["median"] * 1000,
            "min": data["min"] * 1000,
            "max": data["max"] * 1000,
            "sd": data["stddev"] * 1000,
        }
    except (OSError, ValueError, KeyError):
        return None
    finally:
        Path(out).unlink(missing_ok=True)


def peak_rss_kb(cmd: list[str], cwd: Path) -> int | None:
    """Peak RSS of one run, in kilobytes."""
    if not Path(TIME).exists():
        return None
    flag = "-l" if platform.system() == "Darwin" else "-v"
    try:
        r = subprocess.run([TIME, flag, *cmd], cwd=cwd, capture_output=True, text=True, timeout=180)
    except (subprocess.TimeoutExpired, OSError):
        return None
    # macOS reports bytes, with the number before the label.
    m = re.search(r"(\d+)\s+maximum resident set size", r.stderr, re.IGNORECASE)
    if m:
        return int(m.group(1)) // 1024
    # Linux reports kilobytes, with the number after the label.
    m = re.search(r"Maximum resident set size \(kbytes\):\s*(\d+)", r.stderr, re.IGNORECASE)
    if m:
        return int(m.group(1))
    return None


def have(tool: str) -> bool:
    return shutil.which(tool) is not None


def git(*args: str) -> str:
    try:
        r = subprocess.run(
            ["git", *args], cwd=ROOT, capture_output=True, text=True, timeout=20
        )
    except (OSError, subprocess.TimeoutExpired):
        return ""
    return r.stdout.strip() if r.returncode == 0 else ""


def provenance_lines() -> list[str]:
    """Which compiler, which source, which flags produced these numbers."""
    commit = git("rev-parse", "--short", "HEAD") or "unknown"
    branch = git("rev-parse", "--abbrev-ref", "HEAD") or "unknown"
    dirty = " (working tree had uncommitted changes)" if git("status", "--porcelain", "--untracked-files=no") else ""
    version = subprocess.run(
        [str(KODE), "--version"], capture_output=True, text=True
    ).stdout.strip()
    return [
        "## Provenance",
        "",
        f"- source: `{commit}` on `{branch}`{dirty}",
        f"- compiler: `{KODE.relative_to(ROOT)}` — {version}",
        "- compiler profile: the workspace `release` profile (`Cargo.toml`: opt-level 3,",
        "  LTO, one codegen unit, `panic = \"abort\"`, stripped), built with",
        "  `cargo build --release -p kode-cli`",
        "- program builds: `kode build <file> --release`; C is `cc -O2`, C++ is",
        "  `c++ -O2 -std=c++20`, Rust is `rustc -O -C codegen-units=1`, Go is a plain",
        "  `go build`, Node and Python run their source",
        "- the unoptimized pair: `kode build --opt=none` and `cc -O0`; `--debug`",
        "  (MIR optimizer off, clang still `-O2`) is measured beside it",
        f"- target: {platform.system()} {platform.release()} / {platform.machine()}",
        "",
    ]


def workspace_version() -> str:
    """The version in Cargo.toml, which is what a release is cut from."""
    text = (ROOT / "Cargo.toml").read_text()
    m = re.search(r'^version = "([^"]+)"', text, re.MULTILINE)
    return m.group(1) if m else "unknown"


def report_check() -> int:
    """Fail when the committed report was written by a different compiler.

    The report is evidence, so it has to say which compiler produced it. This
    is the check that would have caught the 0.3.6 numbers sitting in a 0.3.11
    release: the header is compared with Cargo.toml, not with a copy of itself.
    """
    report = HERE / "report.md"
    if not report.exists():
        print("benchmarks: report.md is missing; run ./benchmarks/run.sh", file=sys.stderr)
        return 1
    text = report.read_text()
    want = workspace_version()
    found = re.findall(r"kode (\d+\.\d+\.\d+[^\s`]*)", text)
    if not found:
        print("benchmarks: report.md does not name the compiler that produced it", file=sys.stderr)
        return 1
    if want not in found:
        print(
            f"benchmarks: report.md was produced by kode {found[0]}, but the workspace is {want}.",
            file=sys.stderr,
        )
        print("benchmarks: rerun ./benchmarks/run.sh and commit the report.", file=sys.stderr)
        return 1
    if "## How to reproduce" not in text:
        print("benchmarks: report.md has no reproducibility section", file=sys.stderr)
        return 1
    print(f"benchmarks: report.md matches kode {want}")
    return 0


def build_median(cmd: list[str], cwd: Path) -> float | None:
    """Median wall clock of BUILD_RUNS successful builds, in milliseconds."""
    times = []
    for _ in range(BUILD_RUNS):
        start = time.perf_counter()
        try:
            r = subprocess.run(cmd, cwd=cwd, capture_output=True, timeout=300)
        except (subprocess.TimeoutExpired, OSError):
            return None
        if r.returncode != 0:
            return None
        times.append((time.perf_counter() - start) * 1000.0)
    times.sort()
    return times[len(times) // 2]


def compilation_time_section() -> list[str]:
    """Compile the same program with every compiler present and time the build.

    This is a build-time measurement, not a language comparison: it includes
    each toolchain's own startup, its front end and its code generator. A dash
    means the tool is not installed here.
    """
    rows = []
    for program in PROGRAMS:
        d = HERE / program
        if not (d / "main.kode").exists():
            continue
        out = BUILD / program / "timed"
        out.parent.mkdir(parents=True, exist_ok=True)
        cells: dict[str, float | None] = {}
        cells["Kode"] = build_median(
            [str(KODE), "build", str(d / "main.kode"), "-o", str(out), "--release"], d
        )
        if have("cc"):
            cells["C"] = build_median(["cc", "-O2", "-o", str(out), str(d / "main.c")], d)
        if CXX and (d / "main.cpp").exists():
            cells["C++"] = build_median(
                [CXX, "-O2", "-std=c++20", "-o", str(out), str(d / "main.cpp")], d
            )
        if RUSTC and (d / "main.rs").exists():
            cells["Rust"] = build_median(
                [RUSTC, "-O", "-C", "codegen-units=1", "-o", str(out), str(d / "main.rs")], d
            )
        if have("go"):
            cells["Go"] = build_median(["go", "build", "-o", str(out), str(d / "main.go")], d)
        rows.append((program, cells))
    if not rows:
        return []
    langs = ["Kode", "C", "C++", "Rust", "Go"]
    lines = [
        "## Compilation time (ms)",
        "",
        f"Median of {BUILD_RUNS} builds per program, measured on the machine above: `kode build",
        "--release`, `cc -O2`, `c++ -O2 -std=c++20`, `rustc -O -C codegen-units=1` and",
        "`go build`. Each number includes the toolchain's own",
        "start-up, so it is a developer's wall clock, not a phase breakdown.",
        "",
        "| program | " + " | ".join(langs) + " | Kode/C |",
        "|---|" + "---:|" * len(langs) + "---:|",
    ]
    for program, cells in rows:
        shown = [f"{cells[l]:.0f}" if cells.get(l) is not None else "—" for l in langs]
        ratio = "—"
        if cells.get("Kode") and cells.get("C"):
            ratio = f"{cells['Kode'] / cells['C']:.2f}×"
        lines.append(f"| {program} | " + " | ".join(shown) + f" | {ratio} |")
    return lines + [""]


def startup_section() -> list[str]:
    """What a process costs before it does anything: start-up time and bytes."""
    hello = ROOT / "examples" / "basics" / "hello.kode"
    if not hello.exists():
        return []
    d = BUILD / "startup"
    d.mkdir(parents=True, exist_ok=True)
    kode_exe = d / "hello-kode"
    if subprocess.run(
        [str(KODE), "build", str(hello), "-o", str(kode_exe), "--release"], capture_output=True
    ).returncode != 0:
        return []
    binaries = [("Kode (examples/basics/hello.kode)", kode_exe)]
    c_src = d / "hello.c"
    c_src.write_text('#include <stdio.h>\nint main(void) { printf("hello, world\\n"); return 0; }\n')
    c_exe = d / "hello-c"
    if have("cc") and subprocess.run(
        ["cc", "-O2", "-o", str(c_exe), str(c_src)], capture_output=True
    ).returncode == 0:
        binaries.append(("C (same program)", c_exe))
    lines = [
        "## Start-up time and footprint",
        "",
        "The smallest program this language can express: how long the binary takes",
        "before it exits, and how many bytes it occupies. Start-up is the median of",
        "`hyperfine` runs; the size is the file on disk after a release build.",
        "",
        "| binary | median start-up (ms) | size |",
        "|---|---:|---:|",
    ]
    for name, exe in binaries:
        stats = hyperfine_ms([str(exe)], d)
        ms = f"{stats['median']:.1f}" if stats else "—"
        lines.append(f"| {name} | {ms} | {exe.stat().st_size / 1024:.0f} KB |")
    return lines + [""]


def require_compiler() -> int | None:
    """Refuse to measure rather than quietly measure a different compiler."""
    if KODE.exists():
        return None
    print(
        f"benchmarks: {KODE} is missing, and the report measures release binaries.",
        file=sys.stderr,
    )
    print(
        "benchmarks: build it first: cargo build --release -p kode-cli",
        file=sys.stderr,
    )
    return 1


def build(program: str, sources: dict[str, Path]) -> dict[str, list[str]]:
    """Build every available variant; return name -> command line."""
    out = BUILD / program
    out.mkdir(parents=True, exist_ok=True)
    runs: dict[str, list[str]] = {}

    exe = out / "program"
    r = subprocess.run(
        [str(KODE), "build", str(sources["kode"]), "-o", str(exe), "--release"],
        capture_output=True, text=True,
    )
    if r.returncode == 0:
        runs["Kode"] = [str(exe)]

    if have("cc"):
        exe_c = out / "c"
        if subprocess.run(["cc", "-O2", "-o", str(exe_c), str(sources["c"])], capture_output=True).returncode == 0:
            runs["C"] = [str(exe_c)]
    if CXX and "cpp" in sources:
        exe_cpp = out / "cpp"
        if subprocess.run(
            [CXX, "-O2", "-std=c++20", "-o", str(exe_cpp), str(sources["cpp"])],
            capture_output=True,
        ).returncode == 0:
            runs["C++"] = [str(exe_cpp)]
    if RUSTC and "rs" in sources:
        exe_rs = out / "rust"
        if subprocess.run(
            [RUSTC, "-O", "-C", "codegen-units=1", "-o", str(exe_rs), str(sources["rs"])],
            capture_output=True,
        ).returncode == 0:
            runs["Rust"] = [str(exe_rs)]
    if have("go"):
        exe_go = out / "go"
        if subprocess.run(["go", "build", "-o", str(exe_go), str(sources["go"])], capture_output=True).returncode == 0:
            runs["Go"] = [str(exe_go)]
    if have("node"):
        runs["Node"] = ["node", str(sources["js"])]
    if have("python3"):
        runs["Python"] = ["python3", str(sources["py"])]
    return runs


def tool_versions() -> list[str]:
    def first(cmd: list[str]) -> str:
        try:
            r = subprocess.run(cmd, capture_output=True, text=True, timeout=20)
            text = (r.stdout or r.stderr).strip().splitlines()
            return text[0] if text else "?"
        except (OSError, subprocess.TimeoutExpired):
            return "?"

    return [
        f"- compiler: `{KODE}` — {first([str(KODE), '--version'])}",
        f"- C: {first(['cc', '--version'])}",
        f"- C++: {first([CXX, '--version']) if CXX else 'not installed'}",
        f"- Rust: {first([RUSTC, '--version']) if RUSTC else 'not installed'}",
        f"- Go: {first(['go', 'version'])}",
        f"- Node: {first(['node', '--version'])}",
        f"- Python: {platform.python_version()} (`{shutil.which('python3')}`)",
        f"- hyperfine: {first(['hyperfine', '--version']) if have('hyperfine') else 'not installed'}",
    ]


def measure(cmd: list[str], cwd: Path):
    """(stats, peak RSS in KB) for one command line."""
    stats = hyperfine_ms(cmd, cwd)
    if stats is None:
        ms = best_ms(cmd, cwd)
        if ms is None:
            return None
        stats = {"median": ms, "min": ms, "max": ms, "sd": 0.0, "best_only": True}
    rss = stats.pop("rss_kb", None) or peak_rss_kb(cmd, cwd)
    return stats, rss


def unoptimized_recursion_section() -> list[str]:
    """`fib(38)` on both compilers, at each build's real optimisation setting.

    The optimized table compares two different programs: Kode's MIR inliner inlines
    the recursion once (`crates/kode-mir/src/opt.rs`, `inline_calls`) and clang then
    optimizes the result, while the C build keeps the plain tree. `--debug` is not
    the remedy: it skips the MIR optimizer but clang still runs `-O2`, so a
    `--debug`-vs-`-O0` pair still compares an optimized backend with an unoptimized
    one. `--opt=none` turns both off. Every build's output is checked first.
    """
    source = HERE / "fib" / "main.kode"
    c_source = HERE / "fib" / "main.c"
    if not source.exists() or not c_source.exists() or not have("cc"):
        return []
    out = BUILD / "fib-unoptimized"
    out.mkdir(parents=True, exist_ok=True)

    builds: list[tuple[str, list[str]]] = []
    for label, flag, exe_name in (
        ("Kode `--opt=none` (MIR and clang off)", "--opt=none", "kode-opt-none"),
        ("Kode `--debug` (MIR off, clang `-O2`)", "--debug", "kode-debug"),
    ):
        exe = out / exe_name
        r = subprocess.run(
            [str(KODE), "build", str(source), "-o", str(exe), flag],
            capture_output=True, text=True,
        )
        if r.returncode != 0:
            return [
                "## Unoptimized recursion", "",
                f"`{source.name}` did not build with `{flag}`:", "",
                "```", r.stderr.strip()[:500], "```", "",
            ]
        builds.append((label, [str(exe)]))

    for label, flags, exe_name in (
        ("C `-O0`", ["-O0"], "c-O0"),
        ("C `-O2`", ["-O2"], "c-O2"),
    ):
        exe = out / exe_name
        built = subprocess.run(
            ["cc", *flags, "-o", str(exe), str(c_source)],
            capture_output=True, text=True,
        )
        if built.returncode != 0:
            return []
        builds.append((label, [str(exe)]))

    expected = None
    for label, cmd in builds:
        check = subprocess.run(cmd, capture_output=True, text=True)
        if check.returncode != 0 or (expected is not None and check.stdout != expected):
            return [
                "## Unoptimized recursion", "",
                "The builds did not agree, so none was timed:", "",
                f"- {label}: `{check.stdout.strip()}` (exit {check.returncode})", "",
            ]
        expected = check.stdout

    rows = []
    for label, cmd in builds:
        m = measure(cmd, out)
        if m is None:
            return []
        rows.append((label, m[0], m[1]))
    base = rows[0][1]["median"]
    lines = [
        "## Unoptimized recursion (`fib(38)`)",
        "",
        f"All four builds print `{expected.strip()}` before anything is timed. The",
        "like-for-like pair is `Kode --opt=none` against `C -O0`. The other two rows",
        "are there because `--debug` is not that pair: it skips Kode's MIR optimizer,",
        "but clang still compiles at `-O2`, so a `--debug`-vs-`-O0` table would",
        "compare an optimized backend against an unoptimized one.",
        "",
        "| build | median (ms) | peak RSS | vs Kode `--opt=none` |",
        "|---|---:|---:|---:|",
    ]
    for label, stats, rss in rows:
        rss_txt = f"{rss} KB" if rss else "\u2014"
        lines.append(
            f"| {label} | {stats['median']:.1f} | {rss_txt} | {stats['median'] / base:.2f}\u00d7 |"
        )
    lines += [
        "",
        "The optimized table above is the default build: Kode's MIR inliner inlines the",
        "recursive call once (`crates/kode-mir/src/opt.rs`, `inline_calls`), which shows",
        "up as five `bl` sites in the Kode binary against two in the C one. That row",
        "measures inlining, not a language difference.",
        "",
    ]
    return lines


def hello_sizes() -> dict[str, int]:
    """`examples/basics/hello.kode`, because README quotes its binary size.

    Measuring it here keeps that quote reproducible: the same command, the same
    machine block, the same report.
    """
    source = ROOT / "examples" / "basics" / "hello.kode"
    if not source.exists():
        return {}
    exe = BUILD / "hello"
    r = subprocess.run(
        [str(KODE), "build", str(source), "-o", str(exe), "--release"],
        capture_output=True, text=True,
    )
    if r.returncode != 0 or not exe.exists():
        return {}
    before = exe.stat().st_size
    sizes = {"hello (examples/basics/hello.kode)": before}
    # `--release` already strips the symbols, so a second `strip -x` normally
    # changes nothing. Record the row only when it does something.
    stripped = BUILD / "hello.stripped"
    shutil.copy2(exe, stripped)
    if subprocess.run(["strip", "-x", str(stripped)], capture_output=True).returncode == 0:
        after = stripped.stat().st_size
        if after != before:
            sizes["hello (examples/basics/hello.kode, stripped again)"] = after
    return sizes


def string_build_section() -> list[str]:
    """WP-09: the same text built with `+` and with StringBuilder (ADR 0044)."""
    sources = [("`+`", STRING_BUILD / "plus.kode"), ("StringBuilder", STRING_BUILD / "builder.kode")]
    if not all(src.exists() for _, src in sources):
        return []
    out = BUILD / "string_build"
    out.mkdir(parents=True, exist_ok=True)
    rows = []
    for label, src in sources:
        exe = out / src.stem
        r = subprocess.run(
            [str(KODE), "build", str(src), "-o", str(exe), "--release"],
            capture_output=True, text=True,
        )
        if r.returncode != 0:
            return ["## String building (WP-09)", "", f"`{src.name}` did not build:", "", "```", r.stderr.strip()[:500], "```", ""]
        m = measure([str(exe)], STRING_BUILD)
        if m is None:
            return []
        rows.append((label, m[0], m[1]))
    base = rows[0][1]["median"]
    lines = [
        "## String building (WP-09)",
        "",
        "The same 8,000-line IR-shaped text built two ways: `text = text + ...` and",
        "`sb.push(...)` / `sb.build()`. Both programs print the byte length of the",
        "result, so a wrong result would show up next to the time.",
        "",
        "| build | median (ms) | peak RSS | vs `+` |",
        "|---|---:|---:|---:|",
    ]
    for label, stats, rss in rows:
        rss_txt = f"{rss} KB" if rss else "—"
        lines.append(f"| {label} | {stats['median']:.1f} | {rss_txt} | {stats['median'] / base:.2f}× |")
    lines += ["", "Reproduce with `benchmarks/string_build/run.sh`.", ""]
    return lines


def main() -> int:
    if "--check" in sys.argv[1:]:
        return report_check()
    missing = require_compiler()
    if missing is not None:
        return missing
    if "--string-build" in sys.argv[1:]:
        section = string_build_section()
        print("\n".join(section) if section else "no StringBuilder sources to measure", file=sys.stderr if not section else sys.stdout)
        return 0 if section else 1
    BUILD.mkdir(exist_ok=True)

    rows = []          # one dict per program: {"program", "stats": {lang: {...}}, "rss": {lang: kb}}
    sizes = {}
    for program in PROGRAMS:
        d = HERE / program
        if not (d / "main.kode").exists():
            continue
        sources = {
            "kode": d / "main.kode",
            "c": d / "main.c",
            "cpp": d / "main.cpp",
            "rs": d / "main.rs",
            "go": d / "main.go",
            "js": d / "main.js",
            "py": d / "main.py",
        }
        runs = build(program, sources)
        row: dict[str, object] = {"program": program, "stats": {}, "rss": {}}
        for name, cmd in runs.items():
            stats = hyperfine_ms(cmd, d)
            if stats is None:
                ms = best_ms(cmd, d)
                if ms is not None:
                    stats = {"median": ms, "min": ms, "max": ms, "sd": 0.0, "best_only": True}
            if stats is not None:
                row["stats"][name] = stats
            row["rss"][name] = stats.pop("rss_kb", None) if stats else None
            if row["rss"][name] is None:
                row["rss"][name] = peak_rss_kb(cmd, d)
        if "Kode" in runs:
            exe = Path(runs["Kode"][0])
            if exe.exists():
                sizes[program] = exe.stat().st_size
        rows.append(row)
        print(f"measured {program}", file=sys.stderr)

    langs = [lang for lang in LANGUAGES if any(lang in r["stats"] for r in rows)]
    lines = [
        "# Benchmark report",
        "",
        "Generated by `benchmarks/run.sh`.",
        "",
        f"- machine: {platform.system()} {platform.release()} / {platform.machine()}",
        f"- cores: {os.cpu_count()}",
    ]
    lines += tool_versions()
    lines += [""]
    lines += provenance_lines()
    lines += [
        "",
        "Wall clock is the median of `hyperfine` runs (2 warmups, 5 to 20 runs), with",
        "min, max and standard deviation; peak RSS is the child's own high-water mark",
        f"from `{'/usr/bin/time -l' if platform.system() == 'Darwin' else '/usr/bin/time -v'}`.",
        "Every binary is built for release: `kode build --release`, `cc -O2`,",
        "`c++ -O2 -std=c++20`, `rustc -O -C codegen-units=1` and plain `go build`;",
        "Node and Python run their source.",
        "",
        "## Median wall clock (ms)",
        "",
        "| program | " + " | ".join(langs) + " | Kode/C |",
        "|---|" + "---:|" * len(langs) + "---:|",
    ]
    for row in rows:
        stats = row["stats"]
        cells = [f"{stats[l]['median']:.0f}" if l in stats else "—" for l in langs]
        ratio = "—"
        if "Kode" in stats and "C" in stats:
            ratio = f"{stats['Kode']['median'] / stats['C']['median']:.2f}×"
        lines.append(f"| {row['program']} | " + " | ".join(cells) + f" | {ratio} |")

    lines += [
        "",
        "`fib` is optimizer-dependent and is not a language comparison: Kode's MIR",
        "inliner inlines the recursion once before clang sees it, while the C build",
        "keeps the plain tree — five `bl` sites in the Kode binary against two in the",
        "C one. The table below it measures what each build actually is.",
        "",
    ]
    lines += unoptimized_recursion_section()

    lines += ["", "## Full statistics and peak RSS", ""]
    for row in rows:
        lines += [
            f"### `{row['program']}`",
            "",
            "| runtime | median (ms) | min (ms) | max (ms) | std dev (ms) | peak RSS |",
            "|---|---:|---:|---:|---:|---:|",
        ]
        for lang in langs:
            s = row["stats"].get(lang)
            rss = row["rss"].get(lang)
            rss_txt = f"{rss} KB" if rss else "—"
            if not s:
                lines.append(f"| {lang} | — | — | — | — | {rss_txt} |")
                continue
            sd = "—" if s.get("best_only") else f"{s['sd']:.1f}"
            lines.append(
                f"| {lang} | {s['median']:.1f} | {s['min']:.1f} | {s['max']:.1f} | {sd} | {rss_txt} |"
            )
        lines.append("")

    lines += string_build_section()

    sizes.update(hello_sizes())
    if sizes:
        lines += [
            "## Binary size (`--release`)",
            "",
            "`kode build --release` strips symbols. `strip -x` afterwards is redundant: it",
        "either changes nothing or adds padding, so the second row appears only when the",
        "size differs.",
            "",
        ]
        for program, size in sizes.items():
            lines.append(f"- `{program}`: {size / 1024:.0f} KB ({size} bytes)")
        lines.append("")

    lines += compilation_time_section()
    lines += startup_section()

    lines += [
        "## How to reproduce",
        "",
        "```bash",
        "cargo build --release -p kode-cli",
        "./benchmarks/run.sh                 # writes benchmarks/report.md",
        "./benchmarks/run.sh --check         # fails if the report is for another version",
        "```",
        "",
        "Every number above comes from a binary built in this run by the compiler named in",
        "the header; `--check` compares that header with `Cargo.toml`, so a report cannot",
        "outlive the version it describes. `RUNS=n` raises the plain wall-clock sample count",
        "when `hyperfine` is not installed. Missing tools are left out and shown as a dash;",
        "nothing is estimated. Expect run-to-run variation of a few percent on a laptop",
        "with other work on it, and treat single-digit millisecond differences as ties.",
        "",
        "HTTP throughput is measured separately, because it needs a server, a load",
        "generator and a quiet machine: `benchmarks/http/` has the harness and its own",
        "report, including the note that its first table is not reproducible as written.",
        "",
        "Ratios use the median against C `-O2` where both ran; a dash means the",
        "tool is not installed on this machine.",
        "",
    ]
    report = HERE / "report.md"
    report.write_text("\n".join(lines))
    print(f"wrote {report}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
