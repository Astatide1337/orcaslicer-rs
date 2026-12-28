#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCode/RetractWhenCrossingPerimeters.hpp"
#include "GCode/ThumbnailData.hpp"
#include "GCode/PrintExtents.cpp"
#include "GCode/ElegooGCodeProcessorHelper.cpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
struct TestLayer : Layer {
    TestLayer():Layer(0,nullptr,0.2,0.2,0.1) {
        auto region=add_region(nullptr);
        auto &slices=const_cast<SurfaceCollection&>(region->get_slices());
        Polygon p({Point(0,0),Point(10000000,0),Point(10000000,10000000),Point(0,10000000)});
        slices.surfaces.emplace_back(stInternal,ExPolygon(p));
    }
};
template<class T> void bits(T x) {
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof x);
    std::cout<<std::hex<<u<<' '<<std::dec;
}
int main(){
    TestLayer layer;
    RetractWhenCrossingPerimeters retract{};
    GCodeReader reader;
    int x,y,u,v;
    float width,length,temp;
    while(std::cin>>x>>y>>u>>v>>width>>length>>temp){
        std::string line;
        std::getline(std::cin,line);
        Polyline path(Points{Point(x,y),Point(u,v)});
        ExtrusionPath e(erPerimeter,1,width,0.2f);
        e.polyline=Polyline3(path);
        auto b=extrusionentity_extents(e);
        bits(b.min.x());bits(b.min.y());bits(b.max.x());bits(b.max.y());
        reader.parse_line(line,[&](GCodeReader&,const GCodeReader::GCodeLine &l){
            for(const char *model:{"Elegoo Centauri","Elegoo Centauri Carbon 2"})
                bits(estimate_M6211_time(l,model,length,temp,x*1e-6,y*1e-6));
        });
        std::cout<<retract.travel_inside_internal_regions(layer,path)<<"\n";
    }
}
