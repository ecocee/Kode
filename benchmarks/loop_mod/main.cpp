#include <cstdio>

int main() {
    long long total = 0;
    for (long long i = 0; i < 50000000; i++) total += (i * 7 + 3) % 1000;
    std::printf("%lld\n", total);
    return 0;
}
