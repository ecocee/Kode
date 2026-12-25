#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
KODE="$ROOT/target/release/kode"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

if [[ ! -x "$KODE" ]]; then
  echo "missing $KODE; run: cargo build --release -p kode-cli" >&2
  exit 1
fi

# 1. Single-threaded retain/release microbenchmark:
#    Pass a shared class instance into a non-inlined helper 2,000,000 times
#    so retain/release actually executes on every call.
cat >"$TMP/rc_single.kode" <<'EOF'
class Node {
    v: int
    a: int
    b: int
}

fn step(n: Node, i: int) -> int {
    x = n.v + i
    y = n.a + x
    z = n.b + y
    if z < 0 {
        return 0
    }
    return z
}

n = Node(v: 1, a: 2, b: 3)
acc = 0
for i in 0..2000000 {
    acc = (acc + step(n, i)) % 1000000007
}
print(acc)
EOF

# 2. Multithreaded shared-value retain/release (4 tasks x 500,000 calls = 2,000,000 total)
#    All 4 tasks share one heap-allocated string (`rc != -1`) and hammer its atomic refcount.
cat >"$TMP/rc_mt.kode" <<'EOF'
fn step(s: string, i: int) -> int {
    x = s.size() + i
    y = x + 1
    z = y + 2
    if z < 0 {
        return 0
    }
    return z
}

fn worker(s: string, out: Channel<int>) {
    acc = 0
    for i in 0..500000 {
        acc = (acc + step(s, i)) % 1000000007
    }
    send(out, acc)
}

s = "shared_" + "value"
ch: Channel<int> = channel()
t1 = spawn worker(s, ch)
t2 = spawn worker(s, ch)
t3 = spawn worker(s, ch)
t4 = spawn worker(s, ch)
total = recv(ch) + recv(ch) + recv(ch) + recv(ch)
await(t1)
await(t2)
await(t3)
await(t4)
print(total)
EOF

KODE_RC_ELIM=0 "$KODE" build "$TMP/rc_single.kode" --release -o "$TMP/rc_single_noelim" >/dev/null
"$KODE" build "$TMP/rc_single.kode" --release -o "$TMP/rc_single_opt" >/dev/null
KODE_RC_ELIM=0 "$KODE" build "$TMP/rc_mt.kode" --release -o "$TMP/rc_mt_noelim" >/dev/null
"$KODE" build "$TMP/rc_mt.kode" --release -o "$TMP/rc_mt_opt" >/dev/null

echo "=== Microbenchmark outputs ==="
"$TMP/rc_single_opt"
"$TMP/rc_mt_opt"

echo "=== Microbenchmark hyperfine (2M retain/release calls: 1T vs 4T) ==="
hyperfine --style=basic --warmup 2 --runs 5 \
  "$TMP/rc_single_noelim" \
  "$TMP/rc_single_opt" \
  "$TMP/rc_mt_noelim" \
  "$TMP/rc_mt_opt"

echo "=== Reference workloads: KODE_RC_ELIM=0 vs default (Kode 0.3.16) ==="
for name in tree strlist push records sexp; do
  KODE_RC_ELIM=0 "$KODE" build "$ROOT/benchmarks/reference/kode/$name.kode" --release -o "$TMP/${name}_noelim" >/dev/null
  "$KODE" build "$ROOT/benchmarks/reference/kode/$name.kode" --release -o "$TMP/${name}_opt" >/dev/null
  echo "--- $name ---"
  hyperfine --style=basic --warmup 1 --runs 5 "$TMP/${name}_noelim" "$TMP/${name}_opt"
done
