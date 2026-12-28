#include "libslic3r/Fill/FillConcentricInternal.hpp"
static void walls(int pattern, Surface &s, FillParams &params, double spacing, double overlap, int clip) {
    static PrintConfig print;
    static PrintObjectConfig object;
    print.nozzle_diameter.values={.4};
    object.gap_fill_target.value=gftNowhere;
    FillConcentric concentric;
    FillConcentricInternal internal;
    FillSpiralInset spiral;
    Fill *fills[]={&concentric,&internal,&spiral};
    Fill &fill=*fills[pattern==38?0:pattern-35];
    fill.print_config=&print;
    fill.print_object_config=&object;
    fill.spacing=spacing;
    fill.angle=0;
    fill.overlap=overlap;
    fill.loop_clipping=clip;
    fill.no_overlap_expolygons={s.expolygon};
    params.use_arachne=true;
    params.density=1;
    params.dont_adjust=false;
    params.layer_height=.2;
    params.flow=Flow(float(spacing+.05),.2f,.4f);
    params.extrusion_role=erSolidInfill;
    static PrintRegionConfig region;
    if(pattern==38) {
        params.use_arachne=false;
        params.multiline=1;
        params.config=&region;
        region.filter_out_gap_fill.value=.15;
        object.gap_fill_target.value=gftEverywhere;
    }
    ExtrusionEntityCollection result;
    fill.fill_surface_extrusion(&s,params,result.entities);
    std::cout << result.size();
    for(auto *child:result.entities) {
        auto &c=*static_cast<ExtrusionEntityCollection*>(child);
        std::cout << ' ' << c.no_sort << ' ' << c.size();
        for(auto *e:c.entities) {
            auto emit=[](const ExtrusionPath &p) {
                std::cout << ' ' << bits(p.width) << ' ' << bits(p.height) << ' ' << bits(p.mm3_per_mm) << ' ' << p.polyline.size();
                for(auto &q:p.polyline.points) std::cout << ' ' << q.x() << ' ' << q.y();
            };
            if(auto *loop=dynamic_cast<ExtrusionLoop*>(e)) {
                std::cout << ' ' << loop->paths.size();
                for(auto &p:loop->paths) emit(p);
            } else { std::cout << " 1";emit(*static_cast<ExtrusionPath*>(e)); }
        }
    }
    std::cout << '\n';
}
