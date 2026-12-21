#!/usr/bin/env python3
"""Validate fenced `kode` code blocks in tracked Markdown files.

Each fenced block tagged `kode` is extracted, written to a temporary file and
checked with the Kode compiler, reusing the same `kode check` / `kode run`
commands the conformance suite uses. No validation logic is duplicated.

Fence info strings control the mode:

    ```kode            checked with `kode check` (default)
    ```kode check      checked with `kode check`
    ```kode run        compiled and run with `kode run`
    ```kode skip       not validated (snippets, proposed APIs, external deps)

A block whose first non-blank line is `// skip-doc` is also skipped.

Every fenced block under docs/reference/ must have an info string. Tag Kode
examples with `kode` or `kode skip`, and non-Kode examples with their language
(for example `bash` or `text`). An untagged block fails the check so a copied
example cannot silently bypass validation.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

FENCE = re.compile(r"^```kode\b(.*)$")
BLOCK = re.compile(r"^```kode\b([^\n]*)\n(.*?)^```", re.MULTILINE | re.DOTALL)
FENCE_OPEN = re.compile(r"^ {0,3}(`{3,}|~{3,})(.*)$")


def tracked_markdown() -> list[Path]:
    out = subprocess.run(
        [
            "git",
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            "*.md",
        ],
        check=True,
        capture_output=True,
    ).stdout
    return [Path(p) for p in out.decode().split("\0") if p]


def kode_bin() -> str:
    for var in ("KODE_DOC_CHECK_BIN", "KODE_TEST_BIN"):
        val = os.environ.get(var)
        if val:
            return val
    return str(Path("target") / "debug" / "kode")


def untagged_reference_blocks(path: Path, text: str) -> list[int]:
    """Line numbers of fenced blocks without an info string under docs/reference/."""
    if path.parts[:2] != ("docs", "reference"):
        return []
    lines = text.splitlines()
    found: list[int] = []
    i = 0
    while i < len(lines):
        match = FENCE_OPEN.match(lines[i])
        if not match:
            i += 1
            continue
        marker = match.group(1)
        if not match.group(2).strip():
            found.append(i + 1)
        close = re.compile(r"^ {0,3}" + re.escape(marker[0]) + "{" + str(len(marker)) + r",}\s*$")
        i += 1
        while i < len(lines) and not close.match(lines[i]):
            i += 1
        i += 1
    return found


def main() -> int:
    root = Path(__file__).resolve().parent.parent
    os.chdir(root)
    binary = kode_bin()
    failures: list[str] = []
    checked = 0
    skipped = 0
    for path in tracked_markdown():
        text = path.read_text(encoding="utf-8", errors="replace")
        for line in untagged_reference_blocks(path, text):
            failures.append(
                f"{path}:{line}: untagged fenced block in docs/reference/ "
                "(tag it `kode`, `kode skip`, or the language)"
            )
        for match in BLOCK.finditer(text):
            info = match.group(1).strip()
            code = match.group(2)
            mode = "check"
            tokens = info.split()
            if "skip" in tokens:
                mode = "skip"
            elif "run" in tokens:
                mode = "run"
            elif "check" in tokens:
                mode = "check"
            stripped = code.lstrip()
            if stripped.startswith("// skip-doc"):
                mode = "skip"
            if mode == "skip":
                skipped += 1
                continue
            checked += 1
            fd, tmp = tempfile.mkstemp(suffix=".kode")
            try:
                with os.fdopen(fd, "w", encoding="utf-8") as f:
                    f.write(code)
                if mode == "run":
                    cmd = [binary, "run", tmp]
                else:
                    cmd = [binary, "check", tmp]
                result = subprocess.run(cmd, capture_output=True, text=True)
                if result.returncode != 0:
                    detail = (result.stderr or result.stdout).strip()
                    failures.append(f"{path}: {mode} failed\n{detail}")
            finally:
                try:
                    os.remove(tmp)
                except OSError:
                    pass
    print(f"checked {checked} block(s), skipped {skipped}")
    if failures:
        for f in failures:
            print(f)
        print(f"{len(failures)} failing block(s)")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
