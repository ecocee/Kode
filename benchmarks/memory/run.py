#!/usr/bin/env python3
"""Measure Kode's current reference-count runtime on allocation-heavy programs."""

from __future__ import annotations

import json
import os
import platform
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
KODE = ROOT / "target" / "debug" / "kode"

PROGRAMS = {
    "small_objects": """
class Box { value: int = 0 }
i = 0
while i < 100000 {
    x = Box(value: i)
    i += 1
}
print(i)
""",
    "nested_collections": """
xs: [[int]] = []
i = 0
while i < 5000 {
    xs.add([i, i + 1, i + 2])
    i += 1
}
print(len(xs))
""",
    "strings": """
i = 0
while i < 100000 {
    s = "item ${i}"
    i += 1
}
print(i)
""",
}


def peak_rss_kb(exe: Path) -> int | None:
    if sys.platform == "darwin":
        cmd = ["/usr/bin/time", "-l", str(exe)]
        marker = "maximum resident set size"
    else:
        cmd = ["/usr/bin/time", "-f", "%M", str(exe)]
        marker = None
    r = subprocess.run(cmd, capture_output=True, text=True)
    if marker:
        import re
        m = re.search(r"(\d+)\s+maximum resident set size", r.stderr)
        return int(m.group(1)) // 1024 if m else None
    return int(r.stderr.strip()) if r.returncode == 0 and r.stderr.strip().isdigit() else None


def main() -> int:
    if not KODE.exists():
        print(f"missing compiler: {KODE}", file=sys.stderr)
        return 2

    report = {
        "platform": f"{platform.system()} {platform.release()} / {platform.machine()}",
        "compiler": subprocess.run([str(KODE), "--version"], capture_output=True, text=True).stdout.strip(),
        "leak_check": True,
        "programs": {},
    }
    with tempfile.TemporaryDirectory(prefix="kode-memory-bench-") as td:
        td = Path(td)
        for name, source in PROGRAMS.items():
            src = td / f"{name}.kode"
            exe = td / name
            src.write_text(source)
            built = subprocess.run([str(KODE), "build", str(src), "-o", str(exe)], capture_output=True, text=True)
            if built.returncode != 0:
                report["programs"][name] = {"error": built.stderr.strip()}
                continue

            start = time.perf_counter()
            ran = subprocess.run([str(exe)], env={**os.environ, "KODE_LEAK_CHECK": "1"}, capture_output=True, text=True)
            elapsed = (time.perf_counter() - start) * 1000
            rss = peak_rss_kb(exe)
            report["programs"][name] = {
                "exit": ran.returncode,
                "wall_ms": round(elapsed, 3),
                "peak_rss_kb": rss,
                "stdout": ran.stdout.strip(),
                "stderr": ran.stderr.strip(),
            }

    print(json.dumps(report, indent=2, sort_keys=True))
    return 0 if all(v.get("exit") == 0 for v in report["programs"].values()) else 1


if __name__ == "__main__":
    raise SystemExit(main())
