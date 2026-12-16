#!/usr/bin/env bash
# Prove that the selected sanitizer catches a deliberately faulty program.
#
# Usage: ./scripts/sanitize-negative.sh [address|undefined|thread]
# The faulty C program is created in a temporary directory and removed on exit.
# It is never part of the repository or of a Kode production build.
set -euo pipefail

SAN="${1:-address}"
case "$SAN" in
    address | undefined | thread) ;;
    *)
        echo "usage: $0 [address|undefined|thread]" >&2
        exit 2
        ;;
esac

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

case "$SAN" in
    address)
        cat > "$TMP/fault.c" <<'EOF'
#include <stdlib.h>
int main(void) {
    char *p = malloc(1);
    if (!p) return 1;
    p[0] = 1;
    free(p);
    return p[0];
}
EOF
        PATTERN="AddressSanitizer"
        ;;
    undefined)
        cat > "$TMP/fault.c" <<'EOF'
#include <limits.h>
int main(void) {
    int x = INT_MAX;
    x = x + 1;
    return x == 0;
}
EOF
        PATTERN="runtime error"
        ;;
    thread)
        cat > "$TMP/fault.c" <<'EOF'
#include <pthread.h>
volatile int counter;
static void *bump(void *arg) {
    (void)arg;
    for (int i = 0; i < 1000; i++) counter++;
    return 0;
}
int main(void) {
    pthread_t a, b;
    pthread_create(&a, 0, bump, 0);
    pthread_create(&b, 0, bump, 0);
    pthread_join(a, 0);
    pthread_join(b, 0);
    return counter < 0;
}
EOF
        PATTERN="ThreadSanitizer"
        ;;
esac

if [ "$SAN" = thread ]; then
    BUILD=(clang -g -fno-omit-frame-pointer -fsanitize="$SAN" -fno-sanitize-recover=all -pthread "$TMP/fault.c" -o "$TMP/fault")
else
    BUILD=(clang -g -fno-omit-frame-pointer -fsanitize="$SAN" -fno-sanitize-recover=all "$TMP/fault.c" -o "$TMP/fault")
fi
if ! "${BUILD[@]}" >"$TMP/build.log" 2>&1; then
    echo "sanitize-negative: could not build the faulty $SAN program" >&2
    cat "$TMP/build.log" >&2
    exit 1
fi

set +e
"$TMP/fault" >"$TMP/stdout" 2>"$TMP/stderr"
status=$?
set -e

if [ "$status" -eq 0 ]; then
    echo "sanitize-negative: $SAN did not fail the faulty program (exit 0)" >&2
    cat "$TMP/stderr" >&2
    exit 1
fi
if ! grep -q "$PATTERN" "$TMP/stderr"; then
    echo "sanitize-negative: $SAN failed with exit $status but printed no $PATTERN report" >&2
    cat "$TMP/stderr" >&2
    exit 1
fi

echo "sanitize-negative: $SAN caught the injected fault (exit $status)"
