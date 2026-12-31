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

struct Item { int64_t key, id; };
struct Cell { int64_t d; uint64_t key; int64_t id; };
static void show_ids(const char *name, const std::vector<Item> &items)
{
    std::vector<int64_t> ids;
    for (auto &i : items) ids.push_back(i.id);
    show(name, ids);
}

// McIlroy's adversary makes up the values while the sort runs, until it falls back to a heap sort.
static void adversary(int64_t n, bool select)
{
    std::vector<int64_t> value(n, n), ids(n);
    for (int64_t i = 0; i < n; ++i) ids[i] = i;
    int64_t solid = 0, candidate = 0;
    auto less = [&](int64_t x, int64_t y) {
        if (value[x] == n && value[y] == n) value[x == candidate ? x : y] = solid++;
        if (value[x] == n) candidate = x;
        else if (value[y] == n) candidate = y;
        return value[x] < value[y];
    };
    if (select) std::nth_element(ids.begin(), ids.begin() + n / 2, ids.end(), less);
    else std::sort(ids.begin(), ids.end(), less);
    show("adversary", value);
    // The same values with ties.
    std::vector<Item> items(n);
    for (int64_t i = 0; i < n; ++i) items[i] = {value[i] / 3, i};
    auto by = [](const Item &a, const Item &b) { return a.key < b.key; };
    if (select) std::nth_element(items.begin(), items.begin() + n / 2, items.end(), by);
    else std::sort(items.begin(), items.end(), by);
    show_ids("killed", items);
}

static void sorting()
{
    std::mt19937_64 rng(11);
    std::vector<int64_t> sizes;
    for (int64_t n = 0; n <= 40; ++n) sizes.push_back(n);
    for (int64_t n : {63, 64, 65, 127, 128, 129, 130, 200, 255, 256, 257, 300, 513, 1000, 5000}) sizes.push_back(n);
    auto by = [](const Item &a, const Item &b) { return a.key < b.key; };
    for (int64_t n : sizes) {
        for (int pattern = 0; pattern < 8; ++pattern) {
            std::vector<Item> items(n);
            for (int64_t i = 0; i < n; ++i) {
                int64_t r = int64_t(rng() % uint64_t(n + 1));
                int64_t key[] = {r, r / 8, r % 3, 0, i / 3, (n - i) / 3, std::min(i, n - i) / 2, i % 20 == 7 ? r : i};
                items[i] = {key[pattern], i};
            }
            auto a = items;
            std::sort(a.begin(), a.end(), by);
            show_ids("sort", a);
            for (int64_t k : {int64_t(0), n / 10, n / 2, n - 1}) {
                if (k < 0 || k >= n) continue;
                a = items;
                std::nth_element(a.begin(), a.begin() + k, a.end(), by);
                show_ids("nth", a);
            }
            for (int64_t k : {std::min<int64_t>(3, n), n / 3}) {
                a = items;
                std::partial_sort(a.begin(), a.begin() + k, a.end(), by);
                show_ids("partial", a);
            }
            a.clear();
            std::vector<int64_t> popped;
            for (int64_t i = 0; i < n; ++i) {
                a.push_back(items[i]);
                std::push_heap(a.begin(), a.end(), by);
                if (i % 3 == 2) {
                    std::pop_heap(a.begin(), a.end(), by);
                    popped.push_back(a.back().id);
                    a.pop_back();
                }
            }
            show("popped", popped);
            show_ids("heap", a);
            a = items;
            std::make_heap(a.begin(), a.end(), by);
            show_ids("made", a);
            std::sort_heap(a.begin(), a.end(), by);
            show_ids("sorted", a);
            // The comparison of lightning/distance.rs, which is not transitive.
            for (int64_t r : {0, 2, 20}) {
                std::vector<Cell> cells(n);
                for (int64_t i = 0; i < n; ++i)
                    cells[i] = {items[i].key, uint64_t((items[i].key * 7 + i * 13) % 101), i};
                std::stable_sort(cells.begin(), cells.end(), [r](const Cell &a, const Cell &b) {
                    return std::abs(b.d - a.d) > r ? a.d < b.d : a.key < b.key;
                });
                std::vector<int64_t> ids;
                for (auto &c : cells) ids.push_back(c.id);
                show("stable", ids);
            }
            // Plain numbers, which libc++ sorts by other steps.
            std::vector<int64_t> plain;
            std::vector<double> real;
            for (auto &i : items) { plain.push_back(i.key); real.push_back(double(i.key) / 7.); }
            std::sort(plain.begin(), plain.end());
            show("plain", plain);
            std::sort(plain.begin(), plain.end(), std::greater<int64_t>());
            show("greater", plain);
            std::sort(real.begin(), real.end());
            std::vector<uint64_t> raw;
            for (double x : real) raw.push_back(bits(x));
            show("reals", raw);
        }
    }
    for (int64_t n : {100, 1000, 5000}) {
        adversary(n, false);
#ifndef _MSC_VER
        // Microsoft's falls back to medians of medians, which is not ported.
        adversary(n, true);
#endif
    }
}

int main()
{
#ifdef _WIN32
    _setmode(_fileno(stdout), _O_BINARY);
#endif
    std::mt19937_64 rng(7);
    std::vector<uint64_t> sizes;
    for (uint64_t n = 0; n < 80; ++n) sizes.push_back(n);
    for (uint64_t n : {127, 128, 129, 500, 513, 600, 1025, 5000, 40000}) sizes.push_back(n);
    for (uint64_t n : sizes) {
        std::unordered_set<int64_t, Raw> raw;
        std::unordered_map<int64_t, int> hashed;
        std::unordered_multimap<int64_t, int64_t, Raw> multi, crowd;
        std::vector<int64_t> all;
        const int64_t steps[] = {1, 8, 13, 64};
        for (uint64_t i = 0; i < n; ++i) {
            int64_t key = int64_t(rng() % (3 * n + 1)) * steps[n % 4];
            all.push_back(key % 50);
            raw.insert(key);
            hashed[key] = 1;
            multi.emplace(key, int64_t(i));
            // Few keys with many elements each.
            crowd.emplace(key % (int64_t(n) / 4 + 1) * steps[n % 4], int64_t(i));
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
        keys.clear();
        for (auto &e : crowd) keys.push_back(e.second);
        show("crowd", keys);
    }
    sorting();
    for (std::string text : {"", "a", "zig-zag", "adaptivecubic", "a longer text of several blocks"})
        show("string", std::vector<uint64_t>{std::hash<std::string>()(text)});
    for (size_t len = 0; len < 300; ++len) {
        std::string text;
        for (size_t i = 0; i < len; ++i) text += char((i * 37 + len) % 251);
        show("bytes", std::vector<uint64_t>{std::hash<std::string>()(text)});
    }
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
        for (int k = 0; k < 4; ++k) v.push_back(std::uniform_int_distribution<int>(INT32_MIN, INT32_MAX)(small));
        for (int k = 0; k < 4; ++k) v.push_back(std::uniform_int_distribution<int>(int(n), int(n))(small));
        for (int k = 0; k < 20; ++k) v.push_back(std::uniform_int_distribution<int>(0, 1500000000)(small));
        show("extreme", v);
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
