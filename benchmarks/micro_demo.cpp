#include "micro.hpp"
#include <array>
#include <string>
#include <vector>

int main(int argc, char** argv) {
    if (argc != 2) return 1;
    std::vector<unsigned> data(std::stoul(argv[1]));
    for (size_t i = 0; i < data.size(); ++i) data[i] = i % 100;
    reonix::pair([&] {
        size_t pairs = 0;
        for (size_t i = 0; i < data.size(); ++i)
            for (size_t j = 0; j < i; ++j) pairs += data[i] == data[j];
        return pairs;
    }, [&] {
        std::array<size_t, 100> counts{};
        size_t pairs = 0;
        for (auto x : data) pairs += counts[x]++;
        return pairs;
    });
}
