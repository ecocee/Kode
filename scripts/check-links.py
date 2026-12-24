#!/usr/bin/env python3
"""Check relative links in repository Markdown files.

Tracked and untracked non-ignored files are both checked, so a new page is
validated before it is committed. Only relative file links are checked; external
URLs, anchors and code spans are ignored. A directory link is valid when the
directory exists.

The documentation site is also built into a temporary directory, and its
generated HTML pages are checked for missing internal links.
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SITE_BUILD = ROOT / "docs" / "site" / "build.sh"
LINK = re.compile(r"\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")
HREF = re.compile(r'href="([^"]+)"')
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


def check_site() -> tuple[list[str], int]:
    errors: list[str] = []
    with tempfile.TemporaryDirectory(prefix="kode-site-") as tmp:
        env = os.environ.copy()
        env["KODE_SITE_OUT"] = tmp
        out = subprocess.run(
            ["bash", str(SITE_BUILD)],
            cwd=ROOT,
            env=env,
            capture_output=True,
            text=True,
        )
        if out.returncode != 0:
            detail = (out.stderr or out.stdout).strip().splitlines()
            tail = detail[-1] if detail else "no output"
            errors.append(f"site: docs/site/build.sh failed (exit {out.returncode}): {tail}")
            return errors, 0
        root = Path(tmp).resolve()
        if not (root / "index.html").is_file():
            errors.append("site: docs/site/build.sh did not produce index.html")
        pages = sorted(root.rglob("*.html"))
        for page in pages:
            text = page.read_text(encoding="utf-8", errors="replace")
            for target in HREF.findall(text):
                if target.startswith(("http://", "https://", "mailto:", "#", "javascript:")):
                    continue
                clean = target.split("#", 1)[0].split("?", 1)[0]
                if not clean:
                    continue
                if clean == "api/index.html" and not (root / "api").is_dir():
                    continue
                dest = (page.parent / clean).resolve()
                try:
                    dest.relative_to(root)
                except ValueError:
                    errors.append(f"site: {page.relative_to(root)}: link leaves the site: {target}")
                    continue
                if not dest.exists():
                    errors.append(f"site: {page.relative_to(root)}: missing {target}")
        return errors, len(pages)


def main() -> int:
    errors: list[str] = []
    files = tracked_markdown()
    for path in files:
        errors.extend(check(path))
    site_errors, site_pages = check_site()
    errors.extend(site_errors)
    if errors:
        for e in errors:
            print(e)
        print(f"{len(errors)} broken link(s) in {len(files)} file(s)")
        return 1
    print(f"links: {len(files)} Markdown file(s) checked, no broken relative links")
    print(f"site: docs/site/build.sh built {site_pages} HTML page(s), no broken internal links")
    return 0


if __name__ == "__main__":
    sys.exit(main())
