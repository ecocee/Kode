#!/usr/bin/env bash
# Run every standard-library test under tests/std/.
#
# Each test is a Kode program with an optional .out file next to it. A test
# with an .out file must print exactly that text. A test with no .out file
# must still compile and run with exit code 0.
set -euo pipefail
cd "$(dirname "$0")/.."

KODE=./target/debug/kode
if [ ! -x "$KODE" ]; then
    cargo build -q -p kode-cli
fi

shopt -s nullglob
tests=(tests/std/*/*.kode)
if [ ${#tests[@]} -eq 0 ]; then
    echo "std: no tests under tests/std/"
    exit 0
fi

fail=0
for t in "${tests[@]}"; do
    out="${t%.kode}.out"
    if [ -f "$out" ]; then
        expected=$(cat "$out")
        actual=$(KODE_LEAK_CHECK=1 "$KODE" run "$t" 2>&1) || {
            echo "FAIL $t (exit $?)"
            fail=1
            continue
        }
        if [ "$actual" != "$expected" ]; then
            echo "FAIL $t (output differs)"
            diff -u <(printf '%s\n' "$expected") <(printf '%s\n' "$actual") || true
            fail=1
        else
            echo "PASS $t"
        fi
    else
        if KODE_LEAK_CHECK=1 "$KODE" run "$t" >/dev/null 2>&1; then
            echo "PASS $t"
        else
            echo "FAIL $t (exit $?)"
            fail=1
        fi
    fi
done

if [ "$fail" -ne 0 ]; then
    echo "std: ${#tests[@]} test(s), failures above"
    exit 1
fi
echo "std: ${#tests[@]} test(s) passed"
