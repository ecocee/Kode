// Shared scaffolding for the isolated Reference-parity Rust rows.
// Matches Reference's bench/rust/bench.rs so outputs are byte-identical.
#![allow(dead_code)]

pub fn xs_next(x: u64) -> u64 {
    let mut v = x;
    v ^= v << 13;
    v ^= v >> 7;
    v ^= v << 17;
    v
}

// Reduction into [0, k), as C's uint64_t modulo; the result fits an i64.
pub fn xs_mod(x: u64, k: i64) -> i64 { (x % k as u64) as i64 }

// Matches reference's print(i64) and bench.h's emit(): decimal, one per line.
pub fn emit(v: i64) { println!("{}", v); }

// Matches reference's print(u64) for hash checksums that pass 2^63.
pub fn emit_u(v: u64) { println!("{}", v); }
