#include "libslic3r/Fill/FillTpmsD.hpp"
#include "libslic3r/Fill/FillLine.hpp"
#include "libslic3r/Fill/FillHoneycomb.hpp"
#include "libslic3r/Fill/FillConcentric.hpp"
#include "libslic3r/Surface.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    double spacing, overlap, z;
    int clip, outward, adjust, n, pattern, layer; float angle;
    FillParams params;
    while (std::cin >> pattern >> angle >> layer >> z >> spacing >> overlap >> clip >> params.density >> params.multiline >> outward >> adjust >> params.smooth_factor >> params.resolution >> n) {
        Surface s;
        for (int i=0; i<n; ++i) {
            int k; std::cin >> k;
            Polygon p;
            while(k--) {
                coord_t x,y; std::cin >> x >> y;
                p.points.emplace_back(x,y);
            }
            if (!i) s.expolygon.contour = std::move(p);
            else s.expolygon.holes.emplace_back(std::move(p));
        }
        FillConcentric concentric; FillHoneycomb honeycomb; FillLine line; FillTpmsD tpms;
        Fill *patterns[] = {&concentric, &honeycomb, &line, &tpms};
        Fill &f = *patterns[pattern];
        f.z = z;
        params.anchor_length_max = 0;
        f.layer_id = layer;
        f.spacing = spacing;
        f.overlap = overlap;
        f.angle = angle;
        f.loop_clipping = clip;
        params.dont_adjust = !adjust;
        params.fill_order = outward ? SurfaceFillOrder::Outward : SurfaceFillOrder::Default;
        auto paths = f.fill_surface(&s,params);
        uint64_t bits; memcpy(&bits,&f.spacing,sizeof(bits));
        std::cout << bits << ' ' << paths.size();
        for (auto &p: paths) {
            std::cout << ' ' << p.size();
            for (auto &q:p.points) std::cout << ' ' << q.x() << ' ' << q.y();
        }
        std::cout << '\n';
    }
}
