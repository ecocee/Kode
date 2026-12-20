#!/usr/bin/env python3
"""Write docs/site/status.json from the pages that are the source of truth.

The website (kode.ecocee.in) is generated outside this repository, so its copy
of the version, the feature list and the platform matrix is maintained by hand
and can drift from the compiler — it has already advertised constructs the
language does not have. This script turns `docs/STATUS.md` and
`docs/reference/platforms.md` into one file a site build can read instead of retyping
them, and `--check` fails when that file no longer matches the pages.

    python3 scripts/site_status.py            # rewrite docs/site/status.json
    python3 scripts/site_status.py --check    # exit 1 when it is stale (CI)
"""

import json
import pathlib
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
STATUS = ROOT / "docs" / "STATUS.md"
PLATFORMS = ROOT / "docs" / "reference" / "platforms.md"
OUT = ROOT / "docs" / "site" / "status.json"

FACTS_BEGIN = "<!-- generated:facts:begin -->"
FACTS_END = "<!-- generated:facts:end -->"


def cells(line):
    """The cells of one Markdown table row."""
    return [cell.strip() for cell in line.strip().strip("|").split("|")]


def is_table_row(line):
    return line.lstrip().startswith("|")


def is_separator(line):
    return is_table_row(line) and set(line) <= set("|-: ")


def table_after(text, header):
    """Every data row of the first table whose header line starts with `header`."""
    lines = text.splitlines()
    for index, line in enumerate(lines):
        if is_table_row(line) and cells(line)[0] == header:
            rows = []
            for row in lines[index + 1 :]:
                if not is_table_row(row):
                    break
                if is_separator(row):
                    continue
                rows.append(cells(row))
            return rows
    raise SystemExit(f"no table headed `{header}`")


def facts_block(text):
    """The generated key/value block in docs/STATUS.md, as a dict."""
    start = text.index(FACTS_BEGIN)
    end = text.index(FACTS_END)
    block = text[start:end]
    out = {}
    for line in block.splitlines():
        if not is_table_row(line) or is_separator(line):
            continue
        key, value = cells(line)[:2]
        if key != "Measure":
            out[key] = value
    return out


def limits(text):
    """The heading of each bullet under `## Limits`, without its explanation."""
    section = text.split("## Limits", 1)[1].split("\n## ", 1)[0]
    out = []
    for line in section.splitlines():
        line = line.strip()
        if not line.startswith("- **"):
            continue
        parts = line.split("**", 2)
        title = parts[1] if len(parts) >= 3 else line[3:]
        out.append(title.strip().rstrip("."))
    return out


def self_test():
    sample = "## Limits\n\n- **One integer type.** text\n- **No debug information.** text\n\n## Next\n"
    parsed = limits(sample)
    expected = ["One integer type", "No debug information"]
    if parsed != expected:
        print(f"site: self-test failed: parsed {parsed!r}, expected {expected!r}", file=sys.stderr)
        return 1
    print("site: self-test passed.")
    return 0


def main():
    if "--self-test" in sys.argv[1:]:
        return self_test()
    status_text = STATUS.read_text(encoding="utf-8")
    platforms_text = PLATFORMS.read_text(encoding="utf-8")

    snapshot = {
        "generated_by": "scripts/site_status.py",
        "source_of_truth": ["docs/STATUS.md", "docs/reference/platforms.md"],
        "facts": facts_block(status_text),
        "implemented": [
            {"area": row[0], "detail": row[1], "evidence": row[2] if len(row) > 2 else ""}
            for row in table_after(status_text, "Area")
        ],
        "limits": limits(status_text),
        "platforms": [
            {"os": row[0], "architecture": row[1], "status": row[2].replace("*", "")}
            for row in table_after(platforms_text, "OS")
        ],
        "links": {
            "status": "docs/STATUS.md",
            "platforms": "docs/reference/platforms.md",
            "benchmarks": "benchmarks/report.md",
            "errors": "docs/reference/errors/index.md",
        },
    }
    text = json.dumps(snapshot, indent=2, ensure_ascii=False) + "\n"

    if "--check" in sys.argv[1:]:
        if not OUT.exists() or OUT.read_text(encoding="utf-8") != text:
            print(
                "site: docs/site/status.json is stale; run python3 scripts/site_status.py",
                file=sys.stderr,
            )
            return 1
        print("site: docs/site/status.json matches the status pages.")
        return 0

    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(text, encoding="utf-8")
    print(f"site: wrote {OUT.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
