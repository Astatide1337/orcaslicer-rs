#include "libslic3r/MinAreaBoundingBox.hpp"
#include "libslic3r/Polygon.hpp"
#include "libslic3r/Geometry/ConvexHull.hpp"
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
        std::vector<Vec2d> ring;
        for(auto pt:p.points)ring.push_back(pt.cast<double>());
        if(!p.is_counter_clockwise())std::reverse(ring.begin(),ring.end());
        auto chains=Geometry::decompose_convex_polygon_top_bottom(ring);
        for(const auto &chain:{chains.first,chains.second}){
            for(const auto &v:chain)std::cout<<std::distance(ring.begin(),std::find(ring.begin(),ring.end(),v))<<' ';
            std::cout<<"| ";
        }
        for(const auto &v:ring)for(double m:{0.,0.99,1.,1.01})std::cout<<Geometry::inside_convex_polygon(chains,v*m);
        std::cout << "end\n";
    }
}
