#include <boost/log/core.hpp>
#include <oneapi/tbb/global_control.h>
#include "libslic3r/PerimeterGenerator.hpp"
#include "libslic3r/SurfaceCollection.hpp"
#include "libslic3r/ExtrusionEntityCollection.hpp"
#include "libslic3r/Print.hpp"
#include "libslic3r/Layer.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
struct FloatBits { uint64_t value; };
static std::ostream &operator<<(std::ostream &out, FloatBits v) {
    return out << std::hex << v.value << std::dec;
}
template<class T> static FloatBits bits(T x) {
    uint64_t b=0;
    memcpy(&b,&x,sizeof(x));
    return {b};
}
static void emit_path(const ExtrusionPath &p) {
    std::cout << ' ' << p.can_reverse()<<p.is_force_no_extrusion()<<p.z_contoured<<' '<<p.inset_idx<<' '<<bits(p.overhang_degree)<<' '<<p.curve_degree<<' '<< int(p.role()) << ' ' << bits(p.width) << ' ' << bits(p.height) << ' ' << bits(p.mm3_per_mm) << ' ' << p.polyline.size();
    for(auto &q:p.polyline.points) std::cout << ' ' << q.x() << ' ' << q.y();
}
static void emit(const ExtrusionEntityCollection &c){
    std::cout << " C " << c.size()<<' '<<c.inset_idx<<' '<<c.no_sort<<c.can_reverse();
    for(auto *e:c.entities){
        if(auto *l=dynamic_cast<ExtrusionLoop*>(e)){
            std::cout << " L " << l->inset_idx << ' ' << int(l->loop_role()) << ' ' << l->print_after_infill << ' ' << l->paths.size();
            for(auto &p:l->paths) emit_path(p);
        } else if(auto *child=dynamic_cast<ExtrusionEntityCollection*>(e))emit(*child);
        else if(auto *m=dynamic_cast<ExtrusionMultiPath*>(e)){std::cout << " M " << m->inset_idx << " " << m->can_reverse()<<" "<< m->paths.size();for(auto &p:m->paths)emit_path(p);}
        else {std::cout << " P";emit_path(*dynamic_cast<ExtrusionPath*>(e));}
    }
}
struct OracleRegion: LayerRegion {
    OracleRegion(const PrintRegion *r):LayerRegion(nullptr,r){}
};
int main(int argc,char **argv){
    tbb::global_control workers(tbb::global_control::max_allowed_parallelism,1);
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    bool fuzzy=argc>2;
    boost::log::core::get()->set_logging_enabled(false);
    int layer,walls,order,direction,precise,thin,gap,one,n;
    float outer,inner;
    PrintConfig print;
    PrintRegionConfig region;
    PrintObjectConfig object;
    print.nozzle_diameter.values={.4};
    print.resolution.value=.012;
    object.brim_width.value=0;
    region.detect_overhang_wall.value=false;
    region.overhang_reverse.value=false;
    region.top_bottom_infill_wall_overlap.value=17;
    region.top_shell_layers.value=3;
    region.bottom_shell_layers.value=3;
    region.filter_out_gap_fill.value=.15;
    while(std::cin>>layer>>walls>>order>>direction>>precise>>thin>>gap>>one>>outer>>inner>>n){
        region.wall_loops.value=walls;
        region.wall_sequence.value=WallSequence(order);
        region.wall_direction.value=WallDirection(direction);
        region.precise_outer_wall.value=precise;
        region.detect_thin_wall.value=thin;
        region.gap_infill_speed.values={double(gap)};
        region.only_one_wall_top.value=one==1;
        region.only_one_wall_first_layer.value=one==2;
        int spiral=0,extra_walls=0;
        if(n<0){
            n=-n;
            int alternate,brim,align;
            std::cin>>spiral>>extra_walls>>alternate>>brim>>object.raft_layers.value>>region.sparse_infill_density.value>>region.bridge_angle.value>>align>>region.top_shell_layers.value>>region.bottom_shell_layers.value;
            region.alternate_extra_wall.value=alternate;
            region.align_infill_direction_to_model.value=align;
            object.brim_type.value=btOuterOnly;
            object.brim_width.value=brim;
        }
        ExPolygon ex;
        for(int i=0;i<n;i++){
            int k;std::cin>>k;
            Polygon p;p.points.resize(k);
            for(auto &q:p.points) std::cin>>q.x()>>q.y();
            if(i==0)ex.contour=p;else ex.holes.push_back(p);
        }
        SurfaceCollection slices,fill;
        slices.append(ExPolygons{ex},stInternal);
        slices.surfaces[0].extra_perimeters=extra_walls;
        LayerRegionPtrs compatible;
        ExtrusionEntityCollection loops,gaps;
        ExPolygons rest;
        PerimeterGenerator g(&slices,&compatible,.2,.1,Flow(inner,.2f,.4f),&region,&object,&print,spiral,.3,&loops,&gaps,&fill,&rest);
        g.ext_perimeter_flow=Flow(outer,.2f,.4f);
        g.layer_id=layer;
        g.upper_slices_same_region=nullptr;
        int detect,reverse,internal,defer;
        coord_t dx,dy;
        std::cin >> detect >> reverse >> internal >> defer;
        region.detect_overhang_wall.value=detect;
        region.overhang_reverse.value=reverse;
        region.overhang_reverse_internal_only.value=internal;
        region.unsupported_wall_last.value=defer;
        int extra; std::cin >> extra >> dx >> dy;region.extra_perimeters_on_overhangs.value=extra;
        region.counterbore_hole_bridging.value=chbNone;
        region.overhang_reverse_threshold.value=50;
        region.overhang_reverse_threshold.percent=true;
        ExPolygons lower{ex};
        lower.front().translate(dx,dy);
        int bore; std::cin>>bore;
        region.counterbore_hole_bridging.value=CounterboreHoleBridgingOption(bore);
        if(bore && !ex.holes.empty()){lower.front()=ex;auto box=ex.contour.bounding_box();for(auto &p:lower.front().holes[0].points)p+=((p-box.center())/2).eval();}
        g.lower_slices=&lower;
        int top,expand; std::cin >> top >> expand;
        region.top_surface_expansion.value=expand;
        region.top_surface_density.value=100;
        region.infill_wall_overlap.value=11;
        ExPolygons upper{ex}; upper.front().translate(-dx/2,-dy/2);
        if(top)g.upper_slices=&upper;
        g.overhang_flow=Flow::bridging_flow(.4f,.4f);
        int split=0;
        if(fuzzy){
            int kind,noise;
            std::cin>>kind>>noise>>split;
            region.fuzzy_skin.value=FuzzySkinType(kind);
            region.fuzzy_skin_noise_type.value=NoiseType(noise);
            region.fuzzy_skin_first_layer.value=true;
            region.fuzzy_skin_mode.value=FuzzySkinMode(layer%3);
            region.fuzzy_skin_thickness.value=.12;
            region.fuzzy_skin_point_distance.value=.5;
        }
        auto other=region;
        if(split==1)other.fuzzy_skin.value=FuzzySkinType::None;
        if(split==2)other.fuzzy_skin_thickness.value=.07;
        if(split==3)other.fuzzy_skin.value=FuzzySkinType::All;
        PrintRegion ra(region,0),rb(other,0);
        OracleRegion a(&ra),b(&rb);
        if(fuzzy){
            compatible.push_back(&a);
            if(split){
                compatible.push_back(&b);
                auto box=ex.contour.bounding_box();
                auto left=box;left.max.x()=box.center().x();
                auto right=box;right.min.x()=box.center().x();
                a.slices.append(ExPolygons{ExPolygon(left.polygon())},stInternal);
                b.slices.append(ExPolygons{ExPolygon(right.polygon())},stInternal);
            }else a.slices=slices;
            if(!layer)g.lower_slices=nullptr;
        }
        if(argc>1 && std::string(argv[1])=="arachne")g.process_arachne();else g.process_classic();
        emit(loops);emit(gaps);
        std::cout<<" S "<<fill.size();
        for(auto &s:fill.surfaces)std::cout<<' '<<int(s.surface_type)<<' '<<s.extra_perimeters<<' '<<bits(s.bridge_angle)<<' '<<bits(s.thickness)<<' '<<s.thickness_layers;
        for(auto &polys:{to_polygons(fill.surfaces),to_polygons(rest)}){
            std::cout << " R " << polys.size();
            for(auto &p:polys){
                std::cout << ' ' << p.size();
                for(auto &q:p.points)std::cout << ' ' << q.x() << ' ' << q.y();
            }
        }
        std::cout << '\n';
    }
}
