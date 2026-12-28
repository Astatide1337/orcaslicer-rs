#include "libslic3r/SurfaceCollection.hpp"
#include "libslic3r/BridgeDetector.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
static ExPolygons read_regions() {
    int n;
    std::cin >> n;
    ExPolygons regions(n);
    for(auto &region: regions) {
        int count;
        std::cin >> count;
        region.contour.points.resize(count);
        for(auto &p:region.contour.points) std::cin >> p.x() >> p.y();
    }
    return regions;
}
int main() {
    coord_t spacing;
    double angle;
    while(std::cin >> spacing >> angle) {
        auto regions=read_regions();
        auto lower=read_regions();
        BridgeDetector detector(regions,lower,spacing);
        bool ok=detector.detect_angle(angle);
        auto emit_dir=[](const auto &result){auto [v,c]=result;for(double x:{v.x(),v.y(),c}){uint64_t b;std::memcpy(&b,&x,sizeof(b));std::cout << std::hex << b << std::dec << " ";}};
        emit_dir(detect_bridging_direction(Lines{},to_polygons(regions)));
        emit_dir(detect_bridging_direction(to_polygons(regions),to_polygons(lower)));
        uint64_t bits;
        std::memcpy(&bits,&detector.angle,sizeof(bits));
        std::cout << ok << ' ' << std::hex << bits << std::dec;
        for(auto &line:detector.unsupported_edges())
            for(auto &p:line.points) std::cout << ' ' << p.x() << ' ' << p.y();
        for(bool precise:{false,true}) {
            auto covered=detector.coverage(-1,precise);
            std::cout << " | " << covered.size();
            for(auto &poly:covered) {
                std::cout << " " << poly.size();
                for(auto &p:poly.points) std::cout << " " << p.x() << " " << p.y();
            }
        }
        SurfaceCollection surfaces;
        surfaces.append(regions,stBottomBridge);
        surfaces.append(lower,stInternal);
        surfaces.append(regions,stBottomBridge);
        surfaces.surfaces.back().extra_perimeters=2;
        surfaces.simplify(spacing/10.);
        std::vector<SurfacesPtr> groups;
        surfaces.group(&groups);
        std::cout << " | " << surfaces.filter_by_type(stInternal).size();
        for(auto &group:groups) {
            std::cout << " | " << group.size();
            for(auto *surface:group) {
                std::cout << " " << surface->extra_perimeters;
                for(auto &p:surface->expolygon.contour.points) std::cout << " " << p.x() << " " << p.y();
            }
        }
        std::cout << '\n';
    }
}
