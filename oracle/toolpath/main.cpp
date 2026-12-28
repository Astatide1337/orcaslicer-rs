#include "libslic3r/Flow.hpp"
#include "libslic3r/ShortestPath.hpp"
#include "libslic3r/ExtrusionEntityCollection.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
template<class F> static uint64_t bits(F f) {
    uint64_t b = 0;
    memcpy(&b, &f, sizeof(f));
    return b;
}
int main() {
    int role, mode, n;
    float nozzle, height;
    double ratio, percent;
    std::cout << std::hex;
    while (std::cin >> role >> mode >> nozzle >> height >> percent >> ratio >> n) {
        auto f = Flow::new_from_config_width(FlowRole(role), ConfigOptionFloatOrPercent(percent, percent > 0), nozzle, height);
        if (mode == 1) f = f.with_flow_ratio(ratio);
        if (mode == 2) f = Flow::bridging_flow(nozzle, nozzle).with_spacing(nozzle * ratio);
        if (mode == 3) f = f.with_spacing(f.spacing() + height);
        std::cout << bits(f.width()) << ' ' << bits(f.height()) << ' ' << bits(f.spacing()) << ' '
                  << bits(f.mm3_per_mm()) << ' ' << f.scaled_elephant_foot_spacing();
        ExtrusionEntityCollection c, wipes;
        ExtrusionPaths paths;
        Polylines lines;
        for (int i=0; i<n; ++i) {
            int x,y,u,v,k;
            std::cin >> x >> y >> u >> v >> k;
            ExtrusionPath p(erInternalInfill, f.mm3_per_mm(), f.width(), f.height());
            p.polyline = Polyline3(Polyline(Point(x,y), Point(u,v)));
            paths.push_back(p);
            lines.push_back(p.polyline.to_polyline());
            if (k == 1) {
                ExtrusionPathOriented o(erInternalInfill, f.mm3_per_mm(), f.width(), f.height());
                static_cast<ExtrusionPath&>(o) = p;
                c.append(o);
            } else if (k == 2) {
                p.polyline.points.push_back(p.polyline.points.front());
                c.append(ExtrusionLoop(p));
            } else c.append(p);
        }
        Point start(0,0);
        for (auto [i,r] : chain_extrusion_paths(paths, &start)) std::cout << ' ' << i << r;
        extrusion_entities_append_paths_with_wipe(wipes.entities, std::move(lines), erInternalInfill, f.mm3_per_mm(), f.width(), f.height());
        for (auto *e:wipes.entities) {
            auto *m=static_cast<ExtrusionMultiPath*>(e);
            std::cout << ' ' << m->paths.size();
            for (auto &p:m->paths) std::cout << p.is_force_no_extrusion();
        }
        for (auto [i,r] : chain_extrusion_entities(c.entities, &start)) std::cout << ' ' << i << r;
        chain_and_reorder_extrusion_entities(c.entities, start);
        for (auto *e : c.entities) {
            std::cout << ' ' << int(e->role()) << e->can_reverse() << e->is_loop();
            for (auto &p:e->as_polyline().points) std::cout << ' ' << p.x() << ' ' << p.y();
            std::cout << ' ' << e->first_point().x() << ' ' << e->last_point().y() << ' ' << bits(e->total_volume());
        }
        std::cout << '\n';
    }
}
