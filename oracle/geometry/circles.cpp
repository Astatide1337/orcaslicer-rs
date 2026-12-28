#include "libslic3r/Geometry/Circle.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main() {
    size_t n,k;
    while (std::cin >> n >> k) {
        Vec2ds points(n);
        for (auto &p : points) std::cin >> p.x() >> p.y();
        double error = -1;
        auto c = Geometry::circle_ransac(points, k, &error);
        for (double v : {c.center.x(), c.center.y(), c.radius, error}) {
            uint64_t bits;
            std::memcpy(&bits,&v,8);
            std::cout << std::hex << bits << ' ';
        }
        std::cout << "end\n";
    }
}
