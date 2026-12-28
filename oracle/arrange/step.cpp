// Single selected plate, with the CLI's real model setters and tower footprint.
#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "Model.hpp"
#include "ModelArrange.hpp"
#include "PrintConfig.hpp"
#include "GCode/WipeTowerEstimate.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
using namespace Slic3r::arrangement;
uint64_t bits(double v) { uint64_t b; memcpy(&b, &v, 8); return b; }
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    auto defaults = DynamicPrintConfig::full_print_config();
    int width, depth, seq, exclude, tools, n, rotate;
    while (std::cin >> width >> depth >> seq >> exclude >> tools >> n >> rotate) {
        Model model;
        auto config = defaults;
        config.set_key_value("printable_area", new ConfigOptionPoints({{0,0},{double(width),0},{double(width),double(depth)},{0,double(depth)}}));
        config.set_key_value("filament_colour", new ConfigOptionStrings(std::vector<std::string>(tools,"#FFFFFF")));
        config.set_deserialize_strict("layer_height", "0.2");
        config.set_deserialize_strict("purge_in_prime_tower", "0");
        config.set_deserialize_strict("prime_tower_brim_width", "3");
        config.set_deserialize_strict("prime_tower_width", "30");
        config.set_deserialize_strict("print_sequence", seq ? "by object" : "by layer");
        ArrangePolygons items, fixed;
        int height = 0;
        for (int j=0;j<n;j++) {
            int x,y,z,copies;
            std::cin >> x >> y >> z >> copies;
            // PartPlate::estimate_wipe_tower_footprint counts only fully contained instances.
            // These cubes start at (0,0), as does the optional exclusion rectangle.
            if (!exclude && x<=width && y<=depth) height=std::max(height,z);
            auto *obj=model.add_object();
            obj->name=std::to_string(j);
            obj->add_volume(TriangleMesh(its_make_cube(x,y,z)));
            obj->config.set("extruder",j%tools+1);
            for (int k=0;k<copies;k++) {
                auto a=get_instance_arrange_poly(obj->add_instance(),config);
                a.itemid=items.size();
                items.emplace_back(std::move(a));
            }
        }
        ArrangeParams p;
        p.allow_rotations=rotate;
        p.allow_multi_materials_on_same_plate=true;
        p.parallel=false;
        p.is_seq_print=seq;
        p.clearance_height_to_rod=25;
        p.clearance_height_to_lid=80;
        p.clearance_radius=30;
        p.nozzle_height=3;
        p.printable_height=240;
        p.min_obj_distance=0;
        if(seq) p.bed_shrink_x=p.bed_shrink_y=BED_SHRINK_SEQ_PRINT;
        float x=120,y=135;
        if (!seq && tools>1) {
            std::vector<unsigned> ids;
            for(int i=0;i<tools;i++) ids.push_back(i);
            auto f=estimate_wipe_tower_footprint(config,resolve_wipe_tower_type(config),ids,0.2,height);
            float w=f.width,d=f.depth,b=f.brim_width;
            if (y+d+15+b>depth) y=depth-d-15-b;
            if (x+w+15+b>width) x=width-w-15-b;
            x=std::max(15.f,x); y=std::max(15.f,y);
            ArrangePolygon tower;
            tower.is_virt_object=tower.is_wipe_tower=true;
            tower.bed_idx=0;
            tower.poly.contour=BoundingBox(Point(scaled(x-b),scaled(y-b)),Point(scaled(x+w+b),scaled(y+d+b))).polygon();
            fixed.push_back(tower);
        }
        if(exclude) {
            ArrangePolygon a;
            a.bed_idx=0; a.is_virt_object=true; a.height=1;
            a.poly.contour=BoundingBox(Point(0,0),Point(scaled(double(exclude)),scaled(20.))).polygon();
            fixed.push_back(a);
            a.inflation=scaled(1.);p.excluded_regions.push_back(a);
        }
        update_arrange_items(items,fixed,&config,p);
        arrange(items,fixed,get_shrink_bedpts(&config,p),p);
        bool failed=std::any_of(items.begin(),items.end(),[](auto &v){return v.bed_idx!=0;});
        if(!failed){
            for(auto &v:items)v.apply();
            std::sort(model.objects.begin(),model.objects.end(),[](auto a,auto b){return a->instances[0]->arrange_order<b->instances[0]->arrange_order;});
        }
        std::cout<<"RESULT "<<(failed?-21:0)<<' '<<bits(x)<<' '<<bits(y);
        for(auto obj:model.objects) {
            std::cout<<' '<<obj->name;
            for(auto inst:obj->instances)
                std::cout<<' '<<bits(inst->get_offset(X))<<' '<<bits(inst->get_offset(Y))<<' '<<bits(inst->get_rotation(Z));
        }
        std::cout<<std::endl;
    }
}
