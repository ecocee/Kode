#!/usr/bin/env python3
"""Check relative links in repository Markdown files.

Tracked and untracked non-ignored files are both checked, so a new page is
validated before it is committed. Only relative file links are checked; external
URLs, anchors and code spans are ignored. A directory link is valid when the
directory exists.
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

LINK = re.compile(r"\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")
FENCE = re.compile(r"^\s*(```|~~~)")


def tracked_markdown() -> list[Path]:
    out = subprocess.run(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard", "--", "*.md"],
        check=True,
        capture_output=True,
    ).stdout
    return [Path(p) for p in out.decode().split("\0") if p]


def check(path: Path) -> list[str]:
    errors: list[str] = []
    text = path.read_text(encoding="utf-8", errors="replace")
    in_fence = False
    for number, line in enumerate(text.splitlines(), 1):
        if FENCE.match(line):
            in_fence = not in_fence
            continue
        if in_fence:
            continue
        # Drop inline code spans so examples do not count as links.
        line = re.sub(r"`[^`]*`", "", line)
        for target in LINK.findall(line):
            if target.startswith(("http://", "https://", "mailto:", "#")):
                continue
            if "{{" in target or "\n" in target:
                continue
            clean = target.split("#", 1)[0]
            if not clean:
                continue
            dest = (path.parent / clean).resolve()
            if not dest.exists():
                errors.append(f"{path}:{number}: missing {target}")
    return errors


def main() -> int:
    errors: list[str] = []
    files = tracked_markdown()
    for path in files:
        errors.extend(check(path))
    if errors:
        for e in errors:
            print(e)
        print(f"{len(errors)} broken link(s) in {len(files)} file(s)")
        return 1
    print(f"links: {len(files)} Markdown file(s) checked, no broken relative links")
    return 0


if __name__ == "__main__":
    sys.exit(main())
