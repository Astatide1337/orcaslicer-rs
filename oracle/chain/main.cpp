// Include the original translation unit to exercise its internal templates.
#include "ShortestPath.cpp"
#include <iostream>
using namespace Slic3r;
void quarantine(bool);

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    char op;
    size_t n;
    int large, has_start;
    Point start;
    while (std::cin >> op >> n >> large >> has_start >> start.x() >> start.y()) {
        SCALING_FACTOR = large ? 1e-5 : 1e-6;
        auto near = has_start ? &start : nullptr;
        Points points;
        Lines lines;
        Polylines paths;
        std::vector<char> flags;
        std::vector<Vec2d> ends;
        for (size_t i = 0; i < n; ++i) {
            Point a, b;
            int rev;
            std::cin >> a.x() >> a.y() >> b.x() >> b.y() >> rev;
            points.push_back(a);
            lines.emplace_back(a, b);
            paths.emplace_back(Points{a, Point(int(i), -1), b});
            flags.push_back(rev);
            ends.push_back(a.cast<double>());
            ends.push_back(b.cast<double>());
        }
        if (op == 'g' || op == 'r' || op == 'f') {
            auto ep = [&](size_t i, bool first) { return first ? lines[i].a : lines[i].b; };
            auto rev = [&](size_t i) { return flags[i]; };
            auto out = op == 'f' ? chain_segments_greedy_constrained_reversals2(ep, rev, n, near)
                                 : chain_segments_greedy_constrained_reversals(ep, rev, n, near);
            // Same dispatch as chain_extrusion_entities_impl, without entity construction.
            Vec2d s = start.cast<double>();
            if (op == 'r' && n > 1) {
                if (n <= 8)
                    out = chain_segments_exact(ends, flags, near ? &s : nullptr);
                else {
                    improve_chain_by_local_search(out, ends, flags, near ? &s : nullptr);
                    if (near) {
                        auto alt = chain_nearest_next(ends, flags, s);
                        if (chain_travel(alt, ends, s) < chain_travel(out, ends, s) - SCALED_EPSILON) {
                            improve_chain_by_local_search(alt, ends, flags, &s);
                            out = std::move(alt);
                        }
                    }
                }
            }
            for (auto [i, r] : out)
                std::cout << ' ' << 2 * i + r;
        } else if (op == 'e') {
            ExPolygons polys;
            for (const auto &l : lines)
                polys.emplace_back(Points{l.a, Point(l.a.x(), l.b.y()), l.b});
            for (auto i : chain_expolygons(polys))
                std::cout << ' ' << i;
        } else if (op == 'o') {
            reorder_by_shortest_traverse(paths);
            for (auto &pl : paths)
                std::cout << ' ' << pl.points[1].x();
        } else if (op == 'l' || op == 'p') {
            quarantine(op == 'l');
            for (auto &pl : op == 'l' ? chain_lines(lines, large ? 200. : 100.)
                                      : chain_polylines(std::move(paths), near)) {
                std::cout << " |";
                for (auto &p : pl.points)
                    std::cout << ' ' << p.x() << ' ' << p.y();
            }
        } else {
            auto order = op == 'c' ? chain_points(points, near)
                                   : order_points_with_strategy(points,
                                                                op == 's'   ? PrintOrder::Snake
                                                                : op == 'b' ? PrintOrder::BestOfStrategies
                                                                            : PrintOrder::Default,
                                                                near);
            for (auto i : order)
                std::cout << ' ' << i;
        }
        if (op == 'l')
            quarantine(false);
        std::cout << '\n';
    }
}
