#include "libslic3r/ElephantFootCompensation.hpp"
#include "libslic3r/Flow.hpp"
#include <iostream>
#include <numeric>
using namespace Slic3r;

static ExPolygons read() {
    size_t n; std::cin >> n;
    ExPolygons out(n);
    for (ExPolygon &e : out) {
        size_t contours; std::cin >> contours;
        for (size_t c = 0; c < contours; ++ c) {
            size_t k; std::cin >> k;
            Polygon p;
            for (size_t i = 0; i < k; ++ i) { coord_t x, y; std::cin >> x >> y; p.points.emplace_back(x, y); }
            if (c == 0) e.contour = p; else e.holes.push_back(p);
        }
    }
    return out;
}
static void dump(const Points &p) { std::cout << ' ' << p.size(); for (auto &q : p) std::cout << ' ' << q.x() << ' ' << q.y(); }
static void dump(const ExPolygons &v) { std::cout << " E" << v.size(); for (auto &e : v) { std::cout << " (" << e.holes.size(); dump(e.contour.points); for (auto &h : e.holes) dump(h.points); std::cout << ')'; } }
int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    double width, height, amount;
    while (std::cin >> width >> height >> amount) {
        auto input = read();
        dump(height ? elephant_foot_compensation(input, Flow(width, height, 0.4f), amount)
                    : elephant_foot_compensation(input, width, amount));
        std::cout << '\n';
    }
}
