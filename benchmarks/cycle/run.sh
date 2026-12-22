#!/usr/bin/env bash
# Measure the CPU and peak-RAM overhead of the opt-in cycle collector
# (ADR 0066) on a loop that allocates many class objects and stores fields.
#
#   ./benchmarks/cycle/run.sh
#   KODE=./target/release/kode ./benchmarks/cycle/run.sh
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$ROOT"
KODE="${KODE:-./target/debug/kode}"
[[ -x "$KODE" ]] || { echo "ERROR: no compiler at $KODE (build it first)" >&2; exit 2; }
out_dir="$(mktemp -d)"
trap 'rm -rf "$out_dir"' EXIT
"$KODE" build benchmarks/cycle/overhead.kode -o "$out_dir/overhead" >/dev/null || exit 1
TIMEBIN=/usr/bin/time
for mode in off on; do
    best_user=""
    peak_rss=""
    output=""
    for _ in 1 2 3; do
        if [[ "$mode" == on ]]; then
            env KODE_CYCLE_COLLECT=1 "$TIMEBIN" -l "$out_dir/overhead" \
                >"$out_dir/out" 2>"$out_dir/time"
        else
            "$TIMEBIN" -l "$out_dir/overhead" >"$out_dir/out" 2>"$out_dir/time"
        fi
        output=$(cat "$out_dir/out")
        # macOS `time -l`: "0.10 real 0.10 user 0.00 sys" and "N maximum resident set size".
        # GNU time prints "User time (seconds):" and "Maximum resident set size (kbytes)".
        user=$(awk '$4 == "user" { print $3; exit }' "$out_dir/time")
        if [[ -z "$user" ]]; then
            user=$(awk -F': ' '/User time \(seconds\)/ { print $2; exit }' "$out_dir/time")
        fi
        if [[ -n "$user" ]]; then
            best_user=$(awk -v a="$best_user" -v b="$user" 'BEGIN { if (a == "" || b + 0 < a + 0) print b; else print a }')
        fi
        rss=$(awk '/maximum resident set size/ { print $1; exit }' "$out_dir/time")
        if [[ -n "$rss" ]]; then
            peak_rss=$(awk -v a="$peak_rss" -v b="$rss" 'BEGIN { if (a == "" || b + 0 > a + 0) print b; else print a }')
        fi
    done
    echo "collector=$mode best_user_cpu=${best_user:-?}s peak_rss=${peak_rss:-?} output=$output"
done
