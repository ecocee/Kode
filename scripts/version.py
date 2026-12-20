#!/usr/bin/env python3
"""Check that every active version reference agrees with Cargo.toml.

`[workspace.package].version` in the root `Cargo.toml` is the single numeric
version for the compiler, CLI, standard library and docs.
`[workspace.metadata.kode]` holds the separate contracts: language and spec
versions, runtime ABI and layout, release channel, latest stable release,
development target and the compiler compatibility range.

    python3 scripts/version.py --show     # print the resolved version table
    python3 scripts/version.py --check    # exit 1 on any drift (CI)

Historical records (CHANGELOG entries below the latest stable heading, ADRs,
audits, benchmarks and dated planning notes) are intentionally not checked.
"""

import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CARGO = ROOT / "Cargo.toml"
REQUIRED = [
    "language-version",
    "spec-version",
    "runtime-abi",
    "layout-tag-rev",
    "layout-tag",
    "release-channel",
    "latest-stable",
    "development-target",
    "minimum-compiler",
    "compatible-range",
]


def parse_toml_sections(path):
    """Read the simple scalar tables this repository uses (no tomllib on 3.9)."""
    sections = {}
    current = None
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("[") and line.endswith("]"):
            current = line[1:-1].strip()
            sections.setdefault(current, {})
            continue
        if current is None or "=" not in line:
            continue
        key, value = line.split("=", 1)
        key = key.strip()
        value = value.strip()
        if value.startswith('"') and value.endswith('"'):
            value = value[1:-1]
        elif not value.startswith('"'):
            value = value.split("#", 1)[0].strip()
        sections[current][key] = value
    return sections


def semver_tuple(text):
    match = re.fullmatch(r"(\d+)\.(\d+)(?:\.(\d+))?(?:-.*)?", text)
    if not match:
        raise SystemExit(f"version.py: not a semantic version: {text!r}")
    return tuple(int(part or 0) for part in match.groups())


def read_pattern(path, pattern, label, errors):
    text = path.read_text(encoding="utf-8")
    match = re.search(pattern, text)
    if not match:
        errors.append(f"{path.relative_to(ROOT)}: cannot find {label}")
        return None
    return match.group(1)


def check(errors):
    sections = parse_toml_sections(CARGO)
    package = sections.get("workspace.package", {})
    meta = sections.get("workspace.metadata.kode", {})
    version = package.get("version")
    if not version:
        errors.append("Cargo.toml: [workspace.package].version is missing")
        return {}

    for key in REQUIRED:
        if not meta.get(key):
            errors.append(f"Cargo.toml: [workspace.metadata.kode].{key} is missing")

    language = meta.get("language-version", "")
    spec = meta.get("spec-version", "")
    abi = meta.get("runtime-abi", "")
    layout_rev = meta.get("layout-tag-rev", "")
    layout_tag = meta.get("layout-tag", "")
    channel = meta.get("release-channel", "")
    stable = meta.get("latest-stable", "")
    target = meta.get("development-target", "")
    minimum = meta.get("minimum-compiler", "")
    compatible = meta.get("compatible-range", "")

    try:
        version_tuple = semver_tuple(version)
        stable_tuple = semver_tuple(stable)
        target_tuple = semver_tuple(target)
        minimum_tuple = semver_tuple(minimum)
        if minimum_tuple > version_tuple:
            errors.append(f"minimum-compiler {minimum} is newer than version {version}")
        if target_tuple <= version_tuple:
            errors.append(f"development-target {target} must be newer than {version}")
        if channel == "stable" and stable != version:
            errors.append(f"release-channel is stable but latest-stable {stable} != version {version}")
        if channel != "stable" and stable_tuple > version_tuple:
            errors.append(f"latest-stable {stable} is newer than development version {version}")
        if not version.startswith(language + "."):
            errors.append(f"language-version {language} does not match {version}")
        if spec != language:
            errors.append(f"spec-version {spec} != language-version {language}")
        if not re.fullmatch(r"\d{4}", abi):
            errors.append(f"runtime-abi {abi!r} is not four digits")
        if channel not in ("stable", "beta", "nightly", "development"):
            errors.append(f"unknown release-channel {channel!r}")
    except SystemExit as exc:
        errors.append(str(exc))

    # Every workspace crate inherits the one package version; the installer is
    # outside the workspace but ships with the same release.
    for crate in sorted((ROOT / "crates").glob("*/Cargo.toml")):
        text = crate.read_text(encoding="utf-8")
        if "version.workspace = true" not in text:
            errors.append(f"{crate.relative_to(ROOT)}: does not inherit workspace version")
    installer = ROOT / "tools" / "installer" / "Cargo.toml"
    got = read_pattern(installer, r'(?m)^version\s*=\s*"([^"]+)"', "package version", errors)
    if got is not None and got != version:
        errors.append(f"tools/installer/Cargo.toml: version {got} != {version}")

    # Runtime ABI and layout are separate contracts; they must agree with the
    # constants the compiler and runtime actually use.
    target_rs = ROOT / "crates" / "kode-target" / "src" / "lib.rs"
    got = read_pattern(target_rs, r'RUNTIME_ABI:\s*&str\s*=\s*"([^"]+)"', "RUNTIME_ABI", errors)
    if got is not None and got != abi:
        errors.append(f"kode-target RUNTIME_ABI {got} != runtime-abi {abi}")
    got = read_pattern(target_rs, r'LAYOUT_TAG_REV:\s*&str\s*=\s*"([^"]+)"', "LAYOUT_TAG_REV", errors)
    if got is not None and got != layout_rev:
        errors.append(f"kode-target LAYOUT_TAG_REV {got} != layout-tag-rev {layout_rev}")
    got = read_pattern(target_rs, r'LAYOUT_TAG:\s*&str\s*=\s*"([^"]+)"', "LAYOUT_TAG", errors)
    if got is not None and got != layout_tag:
        errors.append("kode-target LAYOUT_TAG differs from Cargo.toml metadata layout-tag")

    rt_rs = ROOT / "crates" / "kode-rt" / "src" / "lib.rs"
    text = rt_rs.read_text(encoding="utf-8")
    expected_rt = layout_tag + r"\0"
    if expected_rt not in text:
        errors.append("kode-rt KODE_RT_LAYOUT does not match metadata layout-tag")
    if f"fn kode_rt_abi_{abi}" not in text:
        errors.append(f"kode-rt does not export kode_rt_abi_{abi}")

    cli = (ROOT / "crates" / "kode-cli" / "src" / "main.rs").read_text(encoding="utf-8")
    if 'env!("CARGO_PKG_VERSION")' not in cli:
        errors.append("kode-cli main.rs does not derive its version from CARGO_PKG_VERSION")
    manifest = (ROOT / "crates" / "kode-cli" / "src" / "manifest.rs").read_text(encoding="utf-8")
    if 'crate::VERSION' not in manifest and 'env!("CARGO_PKG_VERSION")' not in manifest:
        errors.append("kode-cli manifest.rs does not use the shared crate version")

    # Active docs: things a new user reads must name this release, not an old one.
    status = (ROOT / "docs" / "STATUS.md").read_text(encoding="utf-8")
    if f"| Version | {version} |" not in status:
        errors.append(f"docs/STATUS.md facts: Version is not {version}")
    if f"Kode {version} is" not in status:
        errors.append(f"docs/STATUS.md intro does not say Kode {version}")
    if f"`{target}`" not in status and target not in status:
        errors.append(f"docs/STATUS.md does not name development target {target}")

    active_patch_refs = [
        ("README.md", r"(?:Kode|kode|v)(\d+\.\d+\.\d+)"),
        ("docs/assets/banner.svg", r"v(\d+\.\d+\.\d+)"),
        ("docs/guides/getting-started.md", r"kode (\d+\.\d+\.\d+)"),
        ("docs/guides/install.md", r"(?<!releases/)(?:\bVersion |--version |download/v|kode-v|from \./kode-v)(\d+\.\d+\.\d+)"),
    ]
    for rel, pattern in active_patch_refs:
        text = (ROOT / rel).read_text(encoding="utf-8")
        for found in sorted(set(re.findall(pattern, text))):
            if found != version:
                errors.append(f"{rel}: refers to {found}, expected {version}")
    for rel in ("docs/reference/platforms.md", "docs/reference/windows.md"):
        text = (ROOT / rel).read_text(encoding="utf-8")
        for found in sorted(set(re.findall(r"\b(\d+\.\d+\.\d+) release commit", text))):
            if found != stable:
                errors.append(f"{rel}: refers to {found} release commit, expected {stable}")

    site = (ROOT / "docs" / "site" / "status.json").read_text(encoding="utf-8")
    if f'"Version": "{version}"' not in site:
        errors.append(f"docs/site/status.json: Version is not {version}")

    changelog = (ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    headings = re.findall(r"^## (\d+\.\d+\.\d+)\b", changelog, flags=re.MULTILINE)
    if not headings:
        errors.append("CHANGELOG.md: no released version heading")
    elif headings[0] != stable:
        errors.append(f"CHANGELOG.md: latest release heading {headings[0]} != latest-stable {stable}")
    if "## Unreleased" not in changelog:
        errors.append("CHANGELOG.md: Unreleased section is missing")

    guides_pkg = (ROOT / "docs" / "guides" / "packages.md").read_text(encoding="utf-8")
    if f'kode = "{language}"' not in guides_pkg:
        errors.append(f"docs/guides/packages.md: manifest example does not use kode = \"{language}\"")

    versioning = (ROOT / "docs" / "VERSIONING.md").read_text(encoding="utf-8")
    for label, value in (
        ("compiler version", version),
        ("latest stable", stable),
        ("development target", target),
        ("runtime ABI", abi),
        ("language version", language),
    ):
        if value not in versioning:
            errors.append(f"docs/VERSIONING.md does not mention the current {label} {value}")

    # Installers resolve the latest release dynamically and must not pin one.
    for rel in ("install.sh", "install.ps1", "setup.sh", "setup.ps1"):
        text = (ROOT / rel).read_text(encoding="utf-8")
        if re.search(r"releases/download/v\d", text):
            errors.append(f"{rel}: hardcodes a release download URL")

    return {
        "version": version,
        "language-version": language,
        "spec-version": spec,
        "runtime-abi": abi,
        "layout-tag-rev": layout_rev,
        "stdlib-version": version,
        "compiler-version": version,
        "cli-version": version,
        "docs-version": version,
        "release-channel": channel,
        "latest-stable": stable,
        "development-target": target,
        "minimum-compiler": minimum,
        "compatible-range": compatible,
    }


def main(argv):
    mode = argv[1] if len(argv) > 1 else "--check"
    if mode not in ("--check", "--show"):
        raise SystemExit("usage: version.py [--check|--show]")
    errors = []
    table = check(errors)
    if mode == "--show":
        for key, value in table.items():
            print(f"{key}: {value}")
        return 0
    if errors:
        print("version check failed:", file=sys.stderr)
        for error in errors:
            print(f"  - {error}", file=sys.stderr)
        return 1
    print(f"version: all active references match {table['version']} "
          f"(ABI {table['runtime-abi']}, language {table['language-version']})")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
