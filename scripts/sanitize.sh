#!/usr/bin/env bash
# Build and run Kode with a sanitizer enabled on generated programs.
# Usage: ./scripts/sanitize.sh [address|undefined|thread]
# The runtime is built normally; only the clang compile/link of generated
# programs is instrumented, so ASan tracks runtime allocations without requiring
# a matching ASan runtime in the Rust static library.
set -euo pipefail

SAN="${1:-address}"
export KODE_SANITIZE="$SAN"

echo "Sanitizer: $SAN"
echo "Negative check: the sanitizer must catch an injected fault"
./scripts/sanitize-negative.sh "$SAN"

echo "Building compiler (normal toolchain)"
cargo build -p kode-cli 2>&1 | tail -3

echo "Running conformance suite with KODE_SANITIZE=$SAN"
KODE_SANITIZE="$SAN" cargo test -p kode-cli --test conformance 2>&1 | tail -15
