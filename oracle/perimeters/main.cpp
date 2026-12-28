#include "libslic3r/PerimeterGenerator.hpp"
#include <iostream>
namespace Slic3r { Polylines reconnect_polylines(const Polylines &, double); }
using namespace Slic3r;
int main() {
    int n, kind;
    double limit, width;
    while (std::cin >> kind >> width >> limit >> n) {
        Polylines lines(n);
        for (auto &line : lines) {
            int count;
            std::cin >> count;
            line.points.resize(count);
            for (auto &p : line.points) std::cin >> p.x() >> p.y();
        }
        std::cout << brim_puts_outer_walls_first(BrimType(kind),width);
        for (auto &line : reconnect_polylines(lines,limit)) {
            std::cout << ' ' << line.size();
            for (auto &p : line.points) std::cout << ' ' << p.x() << ' ' << p.y();
        }
        std::cout << '\n';
    }
}
