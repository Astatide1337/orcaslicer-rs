#include "libslic3r/MinAreaBoundingBox.hpp"
#include "libslic3r/Polygon.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main() {
    size_t n;
    while (std::cin >> n) {
        Polygon p;
        p.points.resize(n);
        for (auto &pt : p.points) std::cin >> pt.x() >> pt.y();
        MinAreaBoundigBox b(p, MinAreaBoundigBox::pcConvex);
        std::cout << b.axis().x() << ' ' << b.axis().y() << ' ';
        for (double x : {b.angle_to_X(),double(b.width()),double(b.height()),double(unscaled(b.width())),double(unscaled(b.height()))}) {
            uint64_t u;
            std::memcpy(&u,&x,8);
            std::cout << std::hex << u << std::dec << ' ';
        }
        std::cout << "end\n";
    }
}
