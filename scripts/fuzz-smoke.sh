#!/usr/bin/env bash
# Run a short, deterministic fuzz smoke over each compiler fuzz target.
#
# Usage: ./scripts/fuzz-smoke.sh [runs-per-target]
# Requires cargo-fuzz (cargo install cargo-fuzz) and a nightly toolchain.
# The smoke rebuilds its seed corpus from the existing tests and selfhost specs,
# fails if a target crashes or writes a new artifact, and keeps crash artifacts
# for inspection.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

RUNS="${1:-256}"
TOOLCHAIN="${KODE_FUZZ_TOOLCHAIN:-nightly}"

case "$RUNS" in
    '' | *[!0-9]*)
        echo "fuzz-smoke: runs must be a positive integer, got '$RUNS'" >&2
        exit 2
        ;;
esac

if ! command -v cargo-fuzz >/dev/null 2>&1; then
    echo "fuzz-smoke: cargo-fuzz is not installed (cargo install cargo-fuzz)" >&2
    exit 1
fi

./fuzz/seed-corpus.sh --clean

for target in lexer parser sema mir mir_verify; do
    artifacts="fuzz/artifacts/$target"
    before="$(find "$artifacts" -maxdepth 1 -type f 2>/dev/null | LC_ALL=C sort || true)"
    if [ -n "$before" ]; then
        echo "fuzz-smoke: keeping existing artifacts in $artifacts" >&2
    fi
    echo "fuzz-smoke: $target ($RUNS runs)"
    if ! cargo "+$TOOLCHAIN" fuzz run "$target" -- -runs="$RUNS" -seed=1; then
        echo "fuzz-smoke: $target failed; artifacts are kept in $artifacts" >&2
        if [ -d "$artifacts" ]; then
            ls -1 "$artifacts" >&2
        fi
        exit 1
    fi
    after="$(find "$artifacts" -maxdepth 1 -type f 2>/dev/null | LC_ALL=C sort || true)"
    if [ "$after" != "$before" ]; then
        echo "fuzz-smoke: $target produced new crash artifacts in $artifacts:" >&2
        ls -1 "$artifacts" >&2
        exit 1
    fi
done

echo "fuzz-smoke: all targets passed"
