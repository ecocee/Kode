#include <cstddef>
#include <cstdio>
#include <vector>

int main() {
    const long long n = 10000000;
    std::vector<unsigned char> f(static_cast<std::size_t>(n + 1), 1);
    f[0] = 0;
    f[1] = 0;
    for (long long i = 2; i * i <= n; i++)
        if (f[static_cast<std::size_t>(i)])
            for (long long j = i * i; j <= n; j += i) f[static_cast<std::size_t>(j)] = 0;
    long long count = 0;
    for (long long k = 0; k <= n; k++)
        if (f[static_cast<std::size_t>(k)]) count++;
    std::printf("%lld\n", count);
    return 0;
}
