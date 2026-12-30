// Prints how the C++ library of this compiler orders its hash tables, hashes and draws random numbers, for the same
// inputs as crates/cxx/examples/cxx_replay.rs. Needs C++17: g++ -std=c++17 cxx.cpp, or cl /std:c++17 /EHsc cxx.cpp
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <functional>
#include <iterator>
#include <random>
#include <string>
#include <unordered_map>
#include <unordered_set>
#include <vector>
#ifdef _WIN32
#include <fcntl.h>
#include <io.h>
#endif

struct Raw { size_t operator()(int64_t x) const { return size_t(x); } };
template<class C> void show(const char *name, const C &items)
{
    printf("%s", name);
    for (auto x : items) if (sizeof(x) == 8 && !std::is_signed<decltype(x)>::value) printf(" %llu", (unsigned long long) x); else printf(" %lld", (long long) x);
    printf("\n");
}
static uint64_t bits(double x) { uint64_t u; memcpy(&u, &x, 8); return u; }

int main()
{
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    std::mt19937_64 rng(7);
    std::vector<uint64_t> sizes;
    for (uint64_t n = 0; n < 80; ++n) sizes.push_back(n);
    for (uint64_t n : {500, 513, 600, 1025, 5000, 40000}) sizes.push_back(n);
    for (uint64_t n : sizes) {
        std::unordered_set<int64_t, Raw> raw;
        std::unordered_map<int64_t, int> hashed;
        std::unordered_multimap<int64_t, int64_t, Raw> multi;
        std::vector<int64_t> all;
        const int64_t steps[] = {1, 8, 13, 64};
        for (uint64_t i = 0; i < n; ++i) {
            int64_t key = int64_t(rng() % (3 * n + 1)) * steps[n % 4];
            all.push_back(key % 50);
            raw.insert(key);
            hashed[key] = 1;
            multi.emplace(key, int64_t(i));
        }
        show("raw", raw);
        std::vector<int64_t> keys;
        for (auto &e : hashed) keys.push_back(e.first);
        show("std", keys);
        std::vector<int64_t> ids(n);
        for (uint64_t i = 0; i < n; ++i) ids[i] = int64_t(i);
        auto nth = ids;
        auto by = [&all](int64_t a, int64_t b) { return all[a] < all[b]; };
        std::sort(ids.begin(), ids.end(), by);
        show("sort", ids);
        if (n > 0) std::nth_element(nth.begin(), nth.begin() + n / 2, nth.end(), by);
        show("nth", nth);
        keys.clear();
        for (auto &e : multi) keys.push_back(e.second);
        show("multi", keys);
    }
    for (std::string text : {"", "a", "zig-zag", "adaptivecubic", "a longer text of several blocks"})
        show("string", std::vector<uint64_t>{std::hash<std::string>()(text)});
    for (double x : {0., -0., 1., -1.5, 0.1, 1e300}) show("double", std::vector<uint64_t>{std::hash<double>()(x)});
    for (int x : {0, 1, -1, 12345, int(-2147483647 - 1)}) show("int", std::vector<uint64_t>{std::hash<int>()(x)});
    show("bool", std::vector<uint64_t>{std::hash<bool>()(false), std::hash<bool>()(true)});
    std::vector<int64_t> counts;
    for (int64_t n = 1; n < 40; ++n) counts.push_back(n);
    for (int64_t n : {100, 1000, 70000}) counts.push_back(n);
    for (int64_t n : counts) {
        std::mt19937 small((unsigned) n);
        std::mt19937_64 large(n);
        for (int k = 0; k < 3; ++k) {
            std::vector<int64_t> items(n), chosen;
            for (int64_t i = 0; i < n; ++i) items[i] = i;
            auto all = items;
            std::shuffle(items.begin(), items.end(), small);
            std::shuffle(items.begin(), items.end(), large);
            show("shuffle", items);
            std::sample(all.begin(), all.end(), std::back_inserter(chosen), 3, small);
            show("sample", chosen);
        }
        std::vector<int64_t> v;
        for (int k = 0; k < 20; ++k) v.push_back(std::uniform_int_distribution<int>(-3, int(n))(small));
        show("integer", v);
        v.clear();
        for (int k = 0; k < 20; ++k) v.push_back(std::uniform_int_distribution<int>(0, int(n) - 1)(large));
        show("below", v);
        std::vector<uint64_t> r;
        for (int k = 0; k < 20; ++k) r.push_back(bits(std::uniform_real_distribution<double>(0., 1.)(small)));
        show("real", r);
        r.clear();
        for (int k = 0; k < 20; ++k) r.push_back(bits(std::uniform_real_distribution<double>(0., 1.)(large)));
        show("wide", r);
    }
}
