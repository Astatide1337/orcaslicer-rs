#include "libslic3r/ClipperZUtils.hpp"
#include <cstring>
#include <iomanip>
#include <iostream>
#include <sstream>

using namespace Slic3r;
using namespace Slic3r::ClipperZUtils;

int main()
{
    std::string line;
    while (std::getline(std::cin,line)) {
        std::istringstream in(line);
        int op, open, preserve, visit;
        in >> op >> open >> preserve >> visit;
        auto paths = [&] {
            int count;
            in >> count;
            ZPaths paths;
            for (int i = 0; i < count; ++i) {
                int size;
                in >> size;
                ZPath path;
                for (int j = 0; j < size; ++j) {
                    coord_t x,y,z;
                    in >> x >> y >> z;
                    path.emplace_back(x,y,z);
                }
                paths.push_back(std::move(path));
            }
            return paths;
        };
        auto subject = paths(), clip = paths();
        ClipperZIntersectionVisitor::Intersections crossings;
        ClipperZIntersectionVisitor visitor(crossings);
        const ClipType ops[]{ctIntersection,ctUnion,ctDifference,ctXor};
        ZPaths result;
        if (op == 4) {
            VecOfPoints points;
            if (!visit) points = open ? from_zpaths<true>(subject) : from_zpaths<false>(subject);
            else if (open) from_zpaths<true>(subject, points);
            else from_zpaths<false>(subject, points);
            result = preserve ? to_zpaths<true>(points, 12) : to_zpaths<false>(points, 12);
        } else if (op == 5) {
            ExPolygons shapes;
            for (const auto& contour : subject) {
                ExPolygon shape;
                shape.contour.points = from_zpath(contour);
                for (const auto& hole : clip) {
                    Polygon polygon;
                    polygon.points = from_zpath(hole);
                    shape.holes.push_back(std::move(polygon));
                }
                shapes.push_back(std::move(shape));
            }
            coord_t label = -13;
            result = open ? expolygons_to_zpaths<true>(shapes, label) : expolygons_to_zpaths<false>(shapes, label);
            crossings.emplace_back(label, 0);
        } else if (op == 6) {
            result = subject;
            for (auto& path : result) std::sort(path.begin(), path.end(), zpoint_lower);
        } else {
            result = clip_zpaths(ops[op],subject,open,clip,visit ? visitor.clipper_callback() : ZFillCallback{},preserve);
        }
        std::cout << result.size();
        for (const auto& path : result) {
            double signed_area = area(path);
            uint64_t bits = 0;
            std::memcpy(&bits,&signed_area,sizeof(bits));
            std::cout << "|" << std::hex << bits << std::dec;
            for (const auto& point : path)
                std::cout << " " << point.x() << "," << point.y() << "," << point.z();
        }
        for (const auto& [left,right] : crossings) std::cout << "#" << left << "," << right;
        std::cout << '\n';
    }
}
