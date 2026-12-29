#include "ExPolygonsIndex.hpp"
#include <iostream>
#include <sstream>

int main() {
    std::string line;
    while (std::getline(std::cin, line)) {
        std::istringstream input(line);
        Slic3r::ExPolygons shapes;
        unsigned ring_count, points;
        while (input >> ring_count) {
            Slic3r::ExPolygon shape;
            input >> points;
            shape.contour.points.resize(points);
            for (unsigned ring = 1; ring < ring_count; ++ring) {
                input >> points;
                shape.holes.push_back({std::vector<int>(points)});
            }
            shapes.push_back(std::move(shape));
        }
        Slic3r::ExPolygonsIndices indices(shapes);
        std::cout << indices.get_count();
        for (unsigned i = 0; i < indices.get_count(); ++i) {
            auto id = indices.cvt(i);
            std::cout << ' ' << id.expolygons_index << ',' << id.polygon_index << ',' << id.point_index
                      << ',' << indices.cvt(id) << ',' << indices.is_last_point(id);
        }
        std::cout << '\n';
    }
}
