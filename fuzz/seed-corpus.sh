#!/usr/bin/env bash
# Copy existing Kode tests and selfhost specs into cargo-fuzz corpus dirs.
#
# Usage: ./fuzz/seed-corpus.sh [--clean]
# --clean removes the previously generated corpus first, so the smoke run is
# deterministic. Without --clean, existing fuzz discoveries are kept.
# The generated corpus/ tree is ignored by git; tests/ and selfhost/spec remain
# the source of truth for the seed programs.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

CLEAN=0
case "${1:-}" in
    "") ;;
    --clean) CLEAN=1 ;;
    *)
        echo "usage: $0 [--clean]" >&2
        exit 2
        ;;
esac

if [ "$CLEAN" = 1 ]; then
    rm -rf fuzz/corpus
fi

for target in lexer parser sema mir mir_verify; do
    dir="fuzz/corpus/$target"
    mkdir -p "$dir"
    while IFS= read -r file; do
        rel="${file#./}"
        name="${rel//\//_}"
        cp "$file" "$dir/${target}_${name}"
    done < <(find tests/run-pass tests/compile-fail tests/compile-pass selfhost/spec \
        -type f -name '*.kode' | LC_ALL=C sort)
done

echo "seeded $(find fuzz/corpus -type f | wc -l | tr -d ' ') files for 5 targets"
