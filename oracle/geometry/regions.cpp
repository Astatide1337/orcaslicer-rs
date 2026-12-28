#include "libslic3r/PrintConfig.hpp"
#include "libslic3r/ClipperUtils.hpp"
#include "libslic3r/ExPolygon.hpp"
#include <iostream>
using namespace Slic3r;
static Pointfs read_ring() {
    size_t n;
    std::cin >> n;
    Pointfs points(n);
    for (auto &p : points) std::cin >> p.x() >> p.y();
    return points;
}
static void write_ring(const Points &points) {
    std::cout << points.size() << ' ';
    for (auto &p : points) std::cout << p.x() << ' ' << p.y() << ' ';
}
int main() {
    size_t n;
    while (std::cin >> n) {
        PrintConfig cfg;
        auto &bed = cfg.printable_area.values = read_ring();
        auto &exclude = cfg.bed_exclude_area.values = read_ring();
        auto &areas = cfg.extruder_printable_area.values;
        areas.resize(n);
        for (auto &a : areas) a = read_ring();
        write_ring(get_shared_poly(areas, bed).points);
        for (bool share : {false, true}) {
            write_ring(get_bed_shape(cfg, share));
            write_ring(get_bed_shape_with_excluded_area(cfg, share).points);
        }
        ExPolygon a(Polygon::new_scale(bed)), b(Polygon::new_scale(exclude));
        if (n && areas.front().size() >= 3)
            a.holes.push_back(Polygon::new_scale(areas.front()));
        auto line = b.contour.split_at_index(0);
        std::cout << a.overlaps(b) << b.overlaps(a) << a.contour.overlaps(Polygons{b.contour})
            << a.contains(line) << a.contains(Polylines{line}) << a.contains(Line(line.points[0],line.points[1])) << ' ';
        auto simplified = a.contour.simplify(10000.);
        std::cout << simplified.size() << ' ';
        for (auto &p : simplified) write_ring(p.points);
        std::cout << "end\n";
    }
}
