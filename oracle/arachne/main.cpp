#include "libslic3r/Arachne/BeadingStrategy/BeadingStrategyFactory.hpp"
#include "libslic3r/Arachne/SkeletalTrapezoidation.hpp"
#include "libslic3r/Arachne/WallToolPaths.hpp"
#include "libslic3r/Geometry/MedialAxis.hpp"
#include <boost/log/core.hpp>
#include <cstring>
#include <iostream>
#include <unordered_map>
#include <string>
using namespace Slic3r;
using namespace Slic3r::Arachne;
static void check_medial() {
    int lo, hi, rings;
    while (std::cin >> lo >> hi >> rings) {
        ExPolygon e;
        for (int i = 0; i < rings; ++i) {
            Polygon p;
            int n;
            std::cin >> n;
            while (n--) {
                coord_t x, y;
                std::cin >> x >> y;
                p.points.emplace_back(x, y);
            }
            if (i)
                e.holes.push_back(p);
            else
                e.contour = p;
        }
        ThickPolylines paths;
        try {
            Geometry::MedialAxis(lo, hi, e).build(&paths);
        } catch (const Slic3r::OutOfRange &err) {
            std::cout << err.what() << '\n';
            continue;
        }
        std::cout << paths.size();
        for (auto &p : paths) {
            std::cout << ' ' << p.endpoints.first << ' ' << p.endpoints.second << ' ' << p.points.size();
            for (auto &q : p.points)
                std::cout << ' ' << q.x() << ' ' << q.y();
            for (double w : p.width) {
                uint64_t bits;
                std::memcpy(&bits, &w, 8);
                std::cout << ' ' << std::hex << bits << std::dec;
            }
        }
        std::cout << '\n';
    }
}

struct Access : WallToolPaths {
    using WallToolPaths::stitchToolPaths;
};
static void check_lines() {
    int width, count;
    while (std::cin >> width >> count) {
        std::vector<VariableWidthLines> paths(1);
        while (count--) {
            int odd, n;
            std::cin >> odd >> n;
            ExtrusionLine l(0, odd);
            while (n--) {
                coord_t x, y, w;
                std::cin >> x >> y >> w;
                l.junctions.emplace_back(Point(x, y), w, 0);
            }
            paths[0].push_back(l);
        }
        Access::stitchToolPaths(paths, width);
        std::cout << paths[0].size();
        for (auto &l : paths[0]) {
            l.simplify(2500000000LL, 625000000LL, 100000000LL);
            std::cout << ' ' << l.is_odd << ' ' << l.is_closed << ' ' << l.getLength() << ' ' << l.size();
            for (auto &j : l)
                std::cout << ' ' << j.p.x() << ' ' << j.p.y() << ' ' << j.w;
        }
        std::cout << '\n';
    }
}

static void check_beading() {
    int outer, inner, len, thin, bead, feature, limit, offset, radius, thickness, lower, count;
    float angle;
    double split, add, ratio;
    while (std::cin >> outer >> inner >> len >> angle >> thin >> bead >> feature >> split >> add >> limit >> offset >>
           radius >> ratio >> thickness >> lower >> count) {
        auto s = BeadingStrategyFactory::makeStrategy(outer, inner, len, angle, thin, bead, feature, split, add, limit,
                                                      offset, radius, ratio);
        auto n = s->getOptimalBeadCount(thickness);
        auto b = s->compute(thickness, count < 0 ? n : count);
        float anchor = s->getTransitionAnchorPos(lower);
        uint32_t bits;
        std::memcpy(&bits, &anchor, 4);
        std::cout << n << ' ' << s->getOptimalThickness(lower) << ' ' << s->getTransitionThickness(lower) << ' '
                  << s->getTransitioningLength(lower) << ' ' << bits << ' ' << b.total_thickness << ' ' << b.left_over;
        for (size_t i = 0; i < b.bead_widths.size(); ++i)
            std::cout << ' ' << b.bead_widths[i] << ' ' << b.toolpath_locations[i];
        std::cout << '\n';
    }
}

struct Inspect : SkeletalTrapezoidation {
    using SkeletalTrapezoidation::SkeletalTrapezoidation;
    void transition(bool outer) {
        updateIsCentral();
        filterCentral(scaled<coord_t>(0.02));
        if (outer)
            filterOuterCentral();
        updateBeadCount();
        filterNoncentralRegions();
        generateTransitioningRibs();
        generateExtraRibs();
    }
};
static void check_graph(int stage) {
    int step, angle, n;
    while (std::cin >> step >> angle >> n) {
        Polygons p(n);
        for (auto &ring : p) {
            int k;
            std::cin >> k;
            while (k--) {
                coord_t x, y;
                std::cin >> x >> y;
                ring.points.emplace_back(x, y);
            }
        }
        auto s = BeadingStrategyFactory::makeStrategy(400000, 450000, 400000, angle / 1000., true, 200000, 100000, 0.5,
                                                      0.5, 6);
        Inspect st(p, *s, angle / 1000., step, 100000, 25000, 400000);
        if (stage == 2) {
            std::vector<VariableWidthLines> paths;
            st.generateToolpaths(paths, angle == 600);
            std::cout << paths.size();
            for (auto &inset : paths) {
                std::cout << ' ' << inset.size();
                for (auto &line : inset) {
                    std::cout << ' ' << line.inset_idx << ' ' << line.is_odd << ' ' << line.is_closed << ' '
                              << line.size();
                    for (auto &j : line)
                        std::cout << ' ' << j.p.x() << ' ' << j.p.y() << ' ' << j.w << ' ' << j.perimeter_index;
                }
            }
            std::cout << '\n';
            continue;
        }
        if (stage > 0)
            st.transition(angle == 600);
        auto &g = st.graph;
        std::unordered_map<const void *, size_t> ids;
        size_t i = 0;
        for (auto &v : g.nodes)
            ids[&v] = ++i;
        i = 0;
        for (auto &e : g.edges)
            ids[&e] = ++i;
        std::cout << g.nodes.size() << ' ' << g.edges.size();
        for (auto &v : g.nodes)
            std::cout << ' ' << v.p.x() << ' ' << v.p.y() << ' ' << v.data.distance_to_boundary << ' '
                      << ids[v.incident_edge];
        for (auto &e : g.edges)
            std::cout << ' ' << ids[e.from] << ' ' << ids[e.to] << ' ' << ids[e.prev] << ' ' << ids[e.next] << ' '
                      << ids[e.twin] << ' ' << int(e.data.type);
        if (stage > 0) {
            for (auto &v : g.nodes) {
                uint32_t bits;
                std::memcpy(&bits, &v.data.transition_ratio, 4);
                std::cout << ' ' << v.data.bead_count << ' ' << bits;
            }
            for (auto &e : g.edges)
                std::cout << ' ' << e.data.isCentral();
        }
        std::cout << '\n';
    }
}

static void check_walls() {
    int outer, inner, limit, offset, n;
    double height;
    WallToolPathsParams a;
    while (std::cin >> outer >> inner >> limit >> offset >> height >> a.min_bead_width >> a.min_feature_size >>
           a.min_length_factor >> a.wall_transition_length >> a.wall_transition_angle >>
           a.wall_transition_filter_deviation >> a.wall_distribution_count >> a.is_top_or_bottom_layer >>
           a.wall_maximum_resolution >> a.wall_maximum_deviation >> n) {
        Polygons p(n);
        for (auto &ring : p) {
            int k;
            std::cin >> k;
            while (k--) {
                coord_t x, y;
                std::cin >> x >> y;
                ring.points.emplace_back(x, y);
            }
        }
        WallToolPaths maker(p, outer, inner, limit, offset, height, a);
        auto paths = maker.getToolPaths();
        std::vector<ExtrusionLine *> lines;
        std::unordered_map<const ExtrusionLine *, size_t> index;
        std::cout << paths.size();
        for (auto &inset : paths) {
            std::cout << ' ' << inset.size();
            for (auto &line : inset) {
                index[&line] = lines.size();
                lines.push_back(&line);
                std::cout << ' ' << line.inset_idx << ' ' << line.is_odd << ' ' << line.is_closed << ' ' << line.size();
                for (auto &j : line) {
                    double w = j.w;
                    uint64_t bits;
                    std::memcpy(&bits, &w, 8);
                    std::cout << ' ' << j.p.x() << ' ' << j.p.y() << ' ' << std::hex << bits << std::dec << ' '
                              << j.perimeter_index;
                }
            }
        }
        auto &inside = maker.getInnerContour();
        std::cout << ' ' << inside.size();
        for (auto &ring : inside) {
            std::cout << ' ' << ring.size();
            for (auto &v : ring.points)
                std::cout << ' ' << v.x() << ' ' << v.y();
        }
        std::cout << " |";
        for (auto [a, b] : WallToolPaths::getRegionOrder(lines, offset >= 0))
            std::cout << ' ' << index[a] << ' ' << index[b];
        std::cout << '\n';
    }
}
int main(int argc, char **argv) {
    boost::log::core::get()->set_logging_enabled(false);
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    std::string mode = argc > 1 ? argv[1] : "medial";
    if (mode == "medial")
        check_medial();
    else if (mode == "lines")
        check_lines();
    else if (mode == "beading")
        check_beading();
    else if (mode == "graph")
        check_graph(argc - 2);
    else if (mode == "walls")
        check_walls();
    else
        return 2;
}
