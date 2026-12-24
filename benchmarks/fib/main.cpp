#include <cstdio>
#include <cstdlib>

long long fib(long long n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }

int main(int argc, char **argv) {
    long long n = argc > 1 ? std::atoll(argv[1]) : 38;
    std::printf("%lld\n", fib(n));
    return 0;
}
