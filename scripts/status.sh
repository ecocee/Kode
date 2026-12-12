#!/usr/bin/env bash
#
# Regenerate the measured blocks of docs/STATUS.md.
#
#   ./scripts/status.sh            rewrite the facts block
#   ./scripts/status.sh --check    exit 1 when the facts block is stale (CI)
#   ./scripts/status.sh --verify   run the checks, then rewrite the run block
#
# Two blocks, two purposes:
#
#   generated:facts   deterministic repository counts: no date, no host, no
#                     timings. CI compares it byte for byte, so a stale number in
#                     the status page fails the build instead of ageing quietly.
#   generated:runs    what `--verify` actually executed, at which commit, on which
#                     host. Never compared by CI, because it depends on the host;
#                     every number in it has the command that produced it.
#
# Nothing here runs the compiler, so the facts block works on a fresh checkout.
# The counts are the ones the documents used to restate by hand, which is how
# they drifted (46/98 while the tree held 58/112).

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

STATUS="docs/STATUS.md"
FACTS_BEGIN="<!-- generated:facts:begin -->"
FACTS_END="<!-- generated:facts:end -->"
RUNS_BEGIN="<!-- generated:runs:begin -->"
RUNS_END="<!-- generated:runs:end -->"

die() {
    echo "status: $*" >&2
    exit 1
}

# Count lines of a set of files, or 0 when nothing matches.
loc() {
    cat "$@" 2>/dev/null | wc -l | tr -d ' '
}

facts() {
    local version rust_files rust_loc port_files port_loc kode_loc
    local runpass compilefail adrs spec corpus_out in_scope
    local codes_used codes_doc codes_count codes_agree

    version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
    rust_files=$(find crates -name '*.rs' -type f | wc -l | tr -d ' ')
    rust_loc=$(loc $(find crates -name '*.rs' -type f))
    port_files=$(find selfhost -maxdepth 1 -name '*.kode' -type f | wc -l | tr -d ' ')
    port_loc=$(loc selfhost/*.kode)
    kode_loc=$(loc selfhost/*.kode tests/run-pass/*.kode tests/compile-fail/*.kode $(find examples -name '*.kode' -type f | LC_ALL=C sort))
    runpass=$(find tests/run-pass -maxdepth 1 -name '*.kode' -type f | wc -l | tr -d ' ')
    compilefail=$(find tests/compile-fail -maxdepth 1 -name '*.kode' -type f | wc -l | tr -d ' ')
    adrs=$(find docs/adr -maxdepth 1 -name '*.md' -type f | wc -l | tr -d ' ')
    spec=$(find docs/reference/spec -maxdepth 1 -name '*.md' -type f | wc -l | tr -d ' ')
    corpus_out=$(cut -f1 selfhost/spec/corpus-out-of-scope.txt 2>/dev/null |
        grep -v '^#' | grep -v '^$' | sort -u | wc -l | tr -d ' ')
    in_scope=$((runpass - corpus_out))

    codes_used=$(grep -rhoE '"E0[0-9]{3}"' crates --include='*.rs' | tr -d '"' | sort -u)
    codes_doc=$(grep -v "(retired)" docs/reference/errors/index.md | grep -oE 'E0[0-9]{3}' | sort -u)
    codes_count=$(printf '%s\n' "$codes_used" | grep -c . || true)
    if [ "$codes_used" = "$codes_doc" ]; then
        codes_agree="the same set in the compiler and in \`docs/reference/errors/index.md\`"
    else
        codes_agree="**out of sync** with \`docs/reference/errors/index.md\`"
    fi

    cat <<EOF
| Measure | Value |
| --- | --- |
| Version | $version |
| Rust | $rust_files files, $rust_loc lines |
| Kode in the port | $port_files files, $port_loc lines |
| Kode in the port, examples and tests | $kode_loc lines |
| Run-pass / compile-fail programs | $runpass / $compilefail |
| Run-pass programs the self-hosted walk lowers end to end | $in_scope / $runpass ($corpus_out recorded as out of scope) |
| Error codes | $codes_count, $codes_agree |
| Architecture decisions | $adrs |
| Spec chapters | $spec |
EOF
}

# Replace the lines between two markers in docs/STATUS.md with $2.
# A missing marker is an error: silently writing the file back unchanged would
# report success without generating anything, which is the failure mode this
# script exists to prevent.
replace_block() {
    local begin=$1 end=$2 block=$3 tmp
    grep -qF "$begin" "$STATUS" || die "$STATUS has no \`$begin\` marker"
    grep -qF "$end" "$STATUS" || die "$STATUS has no \`$end\` marker"
    tmp=$(mktemp)
    awk -v begin="$begin" -v end="$end" -v block="$block" '
        $0 == begin { print; while ((getline line < block) > 0) print line; close(block); skip = 1; next }
        $0 == end { skip = 0 }
        !skip { print }
    ' "$STATUS" >"$tmp"
    mv "$tmp" "$STATUS"
}

# The committed facts block, for --check.
committed_block() {
    awk -v begin="$1" -v end="$2" '
        $0 == begin { inside = 1; next }
        $0 == end { inside = 0 }
        inside
    ' "$STATUS"
}

check() {
    local want got dir
    dir=$(mktemp -d)
    facts >"$dir/facts"
    committed_block "$FACTS_BEGIN" "$FACTS_END" >"$dir/committed"
    want=$(cat "$dir/facts")
    got=$(cat "$dir/committed")
    if [ "$want" != "$got" ]; then
        echo "status: the measured block in $STATUS is stale." >&2
        diff -u "$dir/committed" "$dir/facts" >&2 || true
        echo "status: run ./scripts/status.sh and commit the result." >&2
        rm -rf "$dir"
        exit 1
    fi
    rm -rf "$dir"
    echo "status: $STATUS is up to date."
}

verify() {
    local out dir passed failed suite lints fmt kfmt gates commit host today
    dir=$(mktemp -d)
    out="$dir/out"

    if cargo test --workspace >"$out" 2>&1; then
        suite="passed"
    else
        suite="**failed**"
    fi
    read -r passed failed < <(awk '/^test result:/ { p += $4; f += $6 } END { print p + 0, f + 0 }' "$out")

    if cargo clippy --workspace --all-targets -- -D warnings >"$out" 2>&1; then
        lints="clean"
    else
        lints="**failed**"
    fi
    if cargo fmt --all --check >"$out" 2>&1; then
        fmt="clean"
    else
        fmt="**failed**"
    fi
    if ./target/debug/kode fmt examples tests/run-pass --check >"$out" 2>&1; then
        kfmt="clean"
    else
        kfmt="**failed**"
    fi
    if ./scripts/selfhost.sh readiness >"$out" 2>&1; then
        gates="ok"
    else
        gates="**failed**"
    fi
    # "R4 checker: 170/170 cases, …" and "work packets: 11 met, 2 blocked (…)".
    level=$(grep -E '^  R[0-9]+ ' "$out" | tail -1 | sed 's/^ *//' || true)
    packets=$(grep -E 'work packets: [0-9]+ met' "$out" | tail -1 |
        sed 's/^ *//; s/ (.*//' || true)
    gates="$gates — $level; $packets"

    commit=$(git rev-parse --short HEAD 2>/dev/null || echo "unknown")
    # A run block written from a dirty tree must not claim to describe a commit.
    if [ -n "$(git status --porcelain 2>/dev/null)" ]; then
        commit="$commit + uncommitted changes"
    fi
    host="$(uname -s) $(uname -m)"
    today=$(date -u +%Y-%m-%d)

    {
        echo "Measured by \`./scripts/status.sh --verify\` at \`$commit\` on $host, $today."
        echo
        echo "| Check | Result |"
        echo "| --- | --- |"
        echo "| \`cargo test --workspace\` | $suite — $passed passed, $failed failed |"
        echo "| \`cargo clippy --workspace --all-targets -- -D warnings\` | $lints |"
        # Not a CI gate: CI formats Kode with `kode fmt`, and several existing
        # test files were never rustfmt'd. Recording it beats hiding it, but the
        # row says so, so a red cell here does not read as a broken build.
        echo "| \`cargo fmt --all --check\` (not a CI gate) | $fmt |"
        echo "| \`kode fmt examples tests/run-pass --check\` | $kfmt |"
        echo "| \`./scripts/selfhost.sh readiness\` | $gates |"
    } >"$dir/runs"

    replace_block "$RUNS_BEGIN" "$RUNS_END" "$dir/runs"
    rm -rf "$dir"
    [ "$suite" = "passed" ] || die "the test suite failed; the run block records it, the exit status is 1"
    echo "status: wrote the run block to $STATUS."
}

case "${1:-}" in
--check)
    check
    ;;
--verify)
    [ -f "$STATUS" ] || die "$STATUS is missing"
    verify
    ;;
"")
    [ -f "$STATUS" ] || die "$STATUS is missing"
    dir=$(mktemp -d)
    facts >"$dir/facts"
    replace_block "$FACTS_BEGIN" "$FACTS_END" "$dir/facts"
    rm -rf "$dir"
    echo "status: rewrote the facts block in $STATUS."
    ;;
*)
    die "usage: $0 [--check|--verify]"
    ;;
esac
