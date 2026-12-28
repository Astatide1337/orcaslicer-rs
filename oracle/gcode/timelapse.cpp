#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "ClipperUtils.hpp"
#include "GCode/TimelapsePosPicker.hpp"
#include "Layer.hpp"
#include <boost/log/core.hpp>
#include <tbb/global_control.h>
#include <iostream>
namespace Slic3r {
Point pick_pos_internal(const Point&,const ExPolygons&,const ExPolygons&,bool,const std::optional<Point>&);
}
using namespace Slic3r;
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    tbb::global_control threads(tbb::global_control::max_allowed_parallelism, 1);
    int x,y,u,v,flags,n;
    auto box=[](int x,int y,int w,int h){return Polygon({Point(x,y),Point(x+w,y),Point(x+w,y+h),Point(x,y+h)});};
    while(std::cin>>x>>y>>u>>v>>flags>>n){
        Model model;
        Polygons avoid,block;
        while(n--){
            int a,b,w,h;
            std::cin>>a>>b>>w>>h;
            auto obj = model.add_object();
            obj->add_volume(make_cube(w/1000000, h/1000000, 5 + n*9));
            obj->add_instance()->set_offset(Vec3d(a/1000000,b/1000000,0));
            avoid.push_back(box(a,b,w,h));
            if(n%2)block.push_back(avoid.back());
        }
        auto area=opening_ex(diff_ex(Polygons{box(0,0,256000000,256000000)},union_(avoid)),scale_(5));
        std::optional<Point> far;
        if(flags&1)far=Point(u,v);
        auto p=pick_pos_internal(Point(x,y),area,union_ex(block),flags&2,far);
        auto config = DynamicPrintConfig::full_print_config();
        config.set_deserialize_strict("printable_area","0x0,256x0,256x256,0x256");
        config.set_deserialize_strict("extruder_clearance_height_to_rod","35");
        config.set_deserialize_strict("extruder_clearance_radius","21.5");
        config.set_deserialize_strict("print_sequence",flags&2 ? "by object" : "by layer");
        config.set_deserialize_strict("timelapse_type",x<50000000 ? "1" : "0");
        Print print;
        print.apply(model, config);
        TimelapsePosPicker picker;
        picker.init(&print,Point(0,0));
        auto layer = const_cast<PrintObject*>(print.objects().back())->add_layer(0,0.2,0.2+abs(y)%25,0.1);
        PosPickCtx ctx{Point(x,y),layer,0,0,std::nullopt,far};
        if(flags&2) ctx.printed_objects.emplace(print.objects().begin(), print.objects().end());
        auto q = picker.pick_pos(ctx);
        std::cout<<p.x()<<" "<<p.y()<<" "<<q.x()<<" "<<q.y()<<" "<<picker.get_is_clear_to_x0(ctx)<<"\n";
    }
}
