#!/usr/bin/env python3
"""Size and peak memory of a wide map (optional scalar values) vs a normal map.

Builds two release binaries with the same 100,000 string-keyed entries:
one `{string: int}` map and one `{string: int?}` wide map, then reports the
file size and median maximum resident set size over RUNS samples.

Run from the repository root after `cargo build --release -p kode-cli`:

    python3 benchmarks/optional_maps/run.py

Environment: KODE_BIN (compiler path), RUNS (default 3), WORK (temporary
workspace folder; default under the system temp directory).
"""

from __future__ import annotations

import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
KODE = Path(os.environ.get("KODE_BIN", ROOT / "target" / "release" / "kode"))
RUNS = int(os.environ.get("RUNS", "3"))

NORMAL = """\
m: {string: int} = {}
for i in 0..100000 {
    m["key_${i}"] = i
}
print(m.len(), m["key_99999"])
"""

WIDE = """\
m: {string: int?} = {}
for i in 0..100000 {
    if i % 2 == 0 {
        m["key_${i}"] = none
    } else {
        m["key_${i}"] = i
    }
}
print(m.len(), m["key_99999"] ?? -1, m["key_99998"] ?? -1)
"""


def build(work: Path, name: str, source: str, expected: str) -> Path:
    src = work / f"{name}.kode"
    binary = work / f"{name}-bin"
    src.write_text(source, encoding="utf-8")
    env = dict(os.environ, KODE_INCREMENTAL_CACHE="off")
    subprocess.run(
        [str(KODE), "build", str(src), "-o", str(binary)],
        check=True,
        env=env,
        stdout=subprocess.DEVNULL,
    )
    out = subprocess.run(
        [str(binary)], check=True, capture_output=True, text=True
    ).stdout.strip()
    if out != expected:
        raise RuntimeError(f"{name}: expected {expected!r}, got {out!r}")
    return binary


def max_rss(binary: Path) -> int:
    time_bin = shutil.which("gtime") or "/usr/bin/time"
    if sys.platform == "darwin":
        args = [time_bin, "-l", str(binary)]
        pattern = re.compile(r"^\s*(\d+)\s+maximum resident set size", re.I)
    else:
        args = [time_bin, "-v", str(binary)]
        pattern = re.compile(r"Maximum resident set size \(kbytes\):\s*(\d+)")
    proc = subprocess.run(args, capture_output=True, text=True)
    if proc.returncode != 0:
        raise RuntimeError(proc.stderr.strip())
    for line in proc.stderr.splitlines():
        m = pattern.search(line)
        if m:
            value = int(m.group(1))
            return value if sys.platform == "darwin" else value * 1024
    raise RuntimeError("maximum resident set size was not reported")


def main() -> None:
    if not KODE.exists():
        sys.exit(f"missing compiler: {KODE}; run cargo build --release -p kode-cli")
    work = Path(
        os.environ.get(
            "WORK", tempfile.mkdtemp(prefix="kode-optional-maps-", dir=tempfile.gettempdir())
        )
    )
    work.mkdir(parents=True, exist_ok=True)
    try:
        normal = build(work, "normal", NORMAL, "100000 99999")
        wide = build(work, "wide", WIDE, "100000 99999 -1")
        rows = []
        for label, binary in (("{string: int}", normal), ("{string: int?}", wide)):
            rss = statistics.median(max_rss(binary) for _ in range(RUNS))
            rows.append((label, binary.stat().st_size, int(rss)))
        if os.environ.get("PRINT_HEADER", "1") == "1":
            print(f"Platform: {platform.platform()} / {platform.machine()}")
            print(f"Compiler: {KODE}")
            print()
        print("| map value | binary size (bytes) | max RSS (bytes) |")
        print("|---|---:|---:|")
        for label, size, rss in rows:
            print(f"| `{label}` (100,000 entries) | {size} | {rss} |")
        n_size, n_rss = rows[0][1], rows[0][2]
        w_size, w_rss = rows[1][1], rows[1][2]
        print()
        print(
            f"Wide map minus normal map: {w_size - n_size:+d} bytes "
            f"({(w_size - n_size) / n_size * 100:+.2f}%), "
            f"{w_rss - n_rss:+d} bytes RSS "
            f"({(w_rss - n_rss) / n_rss * 100:+.2f}%)."
        )
    finally:
        if "WORK" not in os.environ:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
