// Shared scaffolding for the isolated Reference-parity C++ rows.
// The PRNG and output helpers match Reference's bench/cpp/bench.h so outputs are
// byte-identical to the Reference oracle.
#pragma once
#include <cstdint>
#include <cstdio>

#ifndef BENCH_N
#define BENCH_N 1000
#endif

static inline uint64_t xs_next(uint64_t x) {
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    return x;
}

static inline uint64_t xs_mod(uint64_t x, uint64_t k) { return x % k; }

static inline void emit(long long v) { std::printf("%lld\n", v); }
static inline void emit_u(uint64_t v) { std::printf("%llu\n", static_cast<unsigned long long>(v)); }
