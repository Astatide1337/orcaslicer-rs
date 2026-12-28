#include <boost/log/core.hpp>
#include "libslic3r/Geometry/MedialAxis.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    int lo, hi, rings;
    while (std::cin >> lo >> hi >> rings) {
        ExPolygon e;
        for (int i=0; i<rings; ++i) {
            Polygon p;
            int n; std::cin >> n;
            while (n--) {
                coord_t x,y; std::cin >> x >> y;
                p.points.emplace_back(x,y);
            }
            if (i) e.holes.push_back(p); else e.contour = p;
        }
        ThickPolylines paths;
        Geometry::MedialAxis(lo,hi,e).build(&paths);
        std::cout << paths.size();
        for (auto &p : paths) {
            std::cout << ' ' << p.endpoints.first << ' ' << p.endpoints.second << ' ' << p.points.size();
            for (auto &q : p.points) std::cout << ' ' << q.x() << ' ' << q.y();
            for (double w : p.width) {
                uint64_t bits; std::memcpy(&bits,&w,8);
                std::cout << ' ' << std::hex << bits << std::dec;
            }
        }
        std::cout << '\n';
    }
}
