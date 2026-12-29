// Exercise the same factory and draw calls as SL1Archive and SLAPrintSteps.
#include "SLA/RasterBase.hpp"
#include "ExPolygon.hpp"
#include <iostream>
using namespace Slic3r;
int main() {
    size_t w, h, count;
    double mmx, mmy, gamma;
    bool portrait, mx, my;
    while (std::cin >> w >> h >> mmx >> mmy >> gamma >> portrait >> mx >> my >> count) {
        using Base = sla::RasterBase;
        if (portrait) { std::swap(w, h); std::swap(mmx, mmy); }
        Base::Trafo tr(portrait ? Base::roPortrait : Base::roLandscape, {mx, my});
        auto raster = sla::create_raster_grayscale_aa({w,h}, {mmx/w,mmy/h}, gamma, tr);
        while (count--) {
            size_t holes;
            std::cin >> holes;
            ExPolygon p;
            p.holes.resize(holes);
            auto read = [](Polygon &ring) {
                size_t n;
                std::cin >> n;
                ring.points.resize(n);
                for (auto &pt : ring.points) std::cin >> pt.x() >> pt.y();
            };
            read(p.contour);
            for (auto &hole : p.holes) read(hole);
            raster->draw(p);
        }
        std::cout << raster->encode(sla::PPMRasterEncoder{});
        std::cout << raster->encode(sla::PNGRasterEncoder{});
    }
    return std::cin.eof() ? 0 : 1;
}
