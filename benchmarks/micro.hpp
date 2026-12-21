#pragma once
#include <algorithm>
#include <chrono>
#include <cstdlib>
#include <iostream>
#include <stdexcept>
#include <string_view>
#include <utility>

namespace reonix {
template<class F>
auto measure(F& op) {
    auto batch = [&](long long n) {
        using clock = std::chrono::steady_clock;
        auto start = clock::now();
        for (long long i = 0; i < n; ++i) {
            auto value = op();
            asm volatile("" : : "g"(value) : "memory");
        }
        return std::chrono::duration_cast<std::chrono::nanoseconds>(clock::now() - start).count();
    };
    long long n = 1;
    constexpr long long cap = 1LL << 28;
    while (n < cap) {
        auto ns = batch(n);
        if (ns >= 2000000) break;
        n = std::min(cap, n * std::clamp(3000000LL / std::max<long long>(1, ns), 2LL, 16LL));
    }
    return std::make_pair(batch(n), n);
}

template<class A, class B>
void pair(A a, B b) {
    const auto expected = a();
    if (b() != expected) throw std::runtime_error("A/B results differ");
    const char* order = std::getenv("REONIX_ORDER");
    const bool reverse = order && std::string_view(order) == "BA";
    auto first = reverse ? measure(b) : measure(a);
    auto second = reverse ? measure(a) : measure(b);
    if (reverse) std::swap(first, second);
    if (a() != expected || b() != expected) throw std::runtime_error("unstable results");
    std::cout << "[[" << first.first << "," << first.second << "],["
              << second.first << "," << second.second << "]]\n" << expected << "\n";
}
}
