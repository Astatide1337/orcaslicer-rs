// Capture the exact Arachne output separately, so the replay only supplies the
// dependency that is being ported in another crate.
#include "libslic3r/Fill/FillConcentricInternal.hpp"
#include "libslic3r/Arachne/WallToolPaths.hpp"
#include <fstream>
static void walls(std::ostream &out, int pattern, Surface &s, FillParams &params, double spacing, double overlap, int clip) {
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
    auto regions=pattern==36?fill.no_overlap_expolygons:offset_ex(s.expolygon,float(scale_(overlap-.5*spacing)));
    static PrintRegionConfig region;
    if(pattern==38) {
        params.use_arachne=false;
        params.multiline=1;
        params.config=&region;
        region.filter_out_gap_fill.value=.15;
        ExtrusionEntityCollection base;
        fill.fill_surface_extrusion(&s,params,base.entities);
        if(!base.empty()) {
            auto &c=*static_cast<ExtrusionEntityCollection*>(base.entities.front());
            auto rest=union_ex(diff_ex(fill.no_overlap_expolygons,union_ex(c.polygons_covered_by_spacing(10))));
            auto areas=intersection_ex(rest,fill.no_overlap_expolygons);
            double lo=.2*params.flow.scaled_spacing()*(1-INSET_OVERLAP_TOLERANCE);
            double hi=2.*params.flow.scaled_spacing();
            auto gaps=diff_ex(opening_ex(areas,float(lo/2.)),offset2_ex(areas,-float(hi/2.),float(hi/2.+ClipperSafetyOffset)));
            Points starts;
            for(auto &g:gaps) starts.push_back(g.contour.first_point());
            for(size_t i:chain_points(starts)){
                auto &g=gaps[i];
                g.douglas_peucker(SCALED_RESOLUTION*.1);
                auto rings=to_polygons(g);
                out << ' ' << rings.size();
                for(auto &ring:rings){
                    out << ' ' << ring.size();
                    for(auto &q:ring.points) out << ' ' << q.x() << ' ' << q.y();
                }
                ThickPolylines paths;
                g.medial_axis(lo,hi,&paths);
                out << ' ' << paths.size();
                for(auto &p:paths) {
                    out << ' ' << p.size();
                    for(auto &q:p.points) out << ' ' << q.x() << ' ' << q.y();
                    for(auto w:p.width) out << ' ' << bits(w);
                }
            }
        }
        fill.spacing=spacing;
        object.gap_fill_target.value=gftEverywhere;
    } else for(auto &r:regions) {
        coord_t step=pattern==36?params.flow.scaled_spacing():scaled<coord_t>(spacing);
        auto box=r.contour.bounding_box().size().eval();
        auto polygons=pattern==36?to_polygons(r):offset(r,float(step)/2);
        Arachne::WallToolPathsParams settings;
        settings.min_bead_width=.85*.4;
        settings.min_feature_size=.25*.4;
        settings.wall_transition_length=.4;
        settings.wall_transition_angle=10;
        settings.wall_transition_filter_deviation=.25*.4;
        settings.wall_distribution_count=1;
        Arachne::WallToolPaths generator(polygons,step,step,std::max(box.x(),box.y())/step+1,0,params.layer_height,settings);
        auto groups=generator.getToolPaths();
        size_t count=0;
        for(auto &group:groups) for(auto &wall:group) count+=!wall.empty();
        out << ' ' << count;
        for(auto &group:groups) for(auto &wall:group) if(!wall.empty()) {
            auto p=Arachne::to_thick_polyline(wall);
            out << ' ' << wall.inset_idx << ' ' << wall.is_closed << ' ' << p.size();
            for(auto &q:p.points) out << ' ' << q.x() << ' ' << q.y();
            for(auto w:p.width) out << ' ' << bits(w);
        }
    }
    out << '\n';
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
