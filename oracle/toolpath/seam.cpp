#include "libslic3r/ExtrusionEntity.hpp"
#include <cstring>
#include <iostream>
using namespace Slic3r;
static uint64_t bits(double d) {
    uint64_t b;
    memcpy(&b, &d, sizeof(b));
    return b;
}
static void path(const ExtrusionPath &p) {
    std::cout << ' ' << int(p.role()) << ' ' << p.polyline.size();
    for (auto &q:p.polyline.points)
        std::cout << ' ' << q.x() << ' ' << q.y() << ' ' << q.z();
}
static void slopes(const std::vector<ExtrusionPathSloped> &ps) {
    std::cout << ' ' << ps.size();
    for (auto &p:ps) {
        path(p);
        for(auto v:{p.slope_begin,p.slope_end})
            std::cout << ' ' << std::hex << bits(v.z_ratio) << ' ' << bits(v.e_ratio) << std::dec;
    }
}
int main() {
    int w,h,x,y,kind,prefer;
    double gap,length,segment,ratio,clip;
    while (std::cin >> w >> h >> x >> y >> kind >> prefer >> gap >> length >> segment >> ratio >> clip) {
        ExtrusionLoop l;
        Point corners[]={{0,0},{w,0},{w,h},{0,h},{0,0}};
        for(int i=0;i<4;i++) {
            if (!i || kind) l.paths.emplace_back(kind==2 && i==1 ? erOverhangPerimeter : kind==1 ? erPerimeter : erExternalPerimeter, .09, .45, .2);
            auto &p=l.paths.back().polyline.points;
            if(p.empty()) p.emplace_back(corners[i]);
            p.emplace_back(corners[i+1]);
        }
        l.split_at(Point(x,y),prefer);
        std::cout << l.is_smooth(2.,.4) << ' ' << l.paths.size();
        for(auto &p:l.paths) path(p);
        ExtrusionLoopSloped slope(l.paths,gap,length,segment,ratio);
        slope.clip_slope(clip);
        slopes(slope.starts);
        std::cout << ' ' << slope.paths.size();
        for(auto &p:slope.paths) path(p);
        slopes(slope.ends);
        std::cout << '\n';
    }
}
