#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/Print.hpp"
#include "libslic3r/Layer.hpp"
#include "libslic3r/MultiMaterialSegmentation.hpp"
#include <boost/log/core.hpp>
#include <tbb/global_control.h>
#include <iostream>
using namespace Slic3r;
static void dump(const Points &p) { std::cout << ' ' << p.size(); for (auto &q : p) std::cout << ' ' << q.x() << ' ' << q.y(); }
static void dump(const ExPolygons &v) { std::cout << " E" << v.size(); for (auto &e : v) { std::cout << " (" << e.holes.size(); dump(e.contour.points); for (auto &h : e.holes) dump(h.points); std::cout << ')'; } }
int main(){
    tbb::global_control limit(tbb::global_control::max_allowed_parallelism,1);
    boost::log::core::get()->set_logging_enabled(false);
    int fuzzy,n,layers,shell;
    double width,depth;
    while(std::cin>>fuzzy>>n>>layers>>shell>>width>>depth){
        Model model;
        auto obj=model.add_object();
        indexed_triangle_set its;
        ExPolygon slice;
        for(int i=0;i<n;i++){
            int x,y;std::cin>>x>>y;
            slice.contour.points.emplace_back(x,y);
            its.vertices.emplace_back(x*1e-6,y*1e-6,0);
            its.vertices.emplace_back(x*1e-6,y*1e-6,layers*.2);
        }
        for(int i=0;i<n;i++){
            int a=i*2,b=(i+1)%n*2;
            its.indices.emplace_back(a,b,b+1);
            its.indices.emplace_back(a,b+1,a+1);
        }
        for(int i=1;i<n-1;i++){
            its.indices.emplace_back(0,2*i+2,2*i);
            its.indices.emplace_back(1,2*i+1,2*i+3);
        }
        obj->add_volume(TriangleMesh(std::move(its)),ModelVolumeType::MODEL_PART,false);
        obj->add_instance()->set_offset(Vec3d(100.,100.,0.));
        auto config=DynamicPrintConfig::full_print_config();
        config.set_num_filaments(2);
        config.option<ConfigOptionFloats>("filament_diameter")->values={1.75,1.75};
        config.set_deserialize_strict({{"layer_height",.2},{"outer_wall_line_width",.45},
            {"top_shell_layers",shell},{"bottom_shell_layers",shell},{"mmu_segmented_region_max_width",width},
            {"mmu_segmented_region_interlocking_depth",depth}});
        Print print;
        print.apply(model,config);
        if(print.config().filament_diameter.size()!=2) throw std::runtime_error("unexpected filament count");
        auto po=print.get_object(0);
        auto v=po->model_object()->volumes.front();
        auto &paint=fuzzy?v->fuzzy_skin_facets:v->mmu_segmentation_facets;
        for(int i=0;i<4*n-4;i++){
            int color;std::cin>>color;
            if(color) paint.set_triangle_from_string(i,color==1?"4":"8");
        }
        for(int i=0;i<layers;i++){
            auto l=po->add_layer(i,.2,.2*(i+1),.2*i+.1);
            l->add_region(&po->printing_region(0))->slices.append(ExPolygons{slice},stInternal);
        }
        auto result=fuzzy?fuzzy_skin_segmentation_by_painting(*po,[]{})
                         :multi_material_segmentation_by_painting(*po,[]{});
        for(auto &layer:result) for(auto &region:layer) dump(region);
        std::cout<<std::endl;
    }
}
