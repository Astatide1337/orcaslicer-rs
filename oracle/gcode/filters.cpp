#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCodeReader.hpp"
#include "GCode/SpiralVase.hpp"
#include "GCode/AdaptivePAInterpolator.hpp"
#include "GCode/SmallAreaInfillFlowCompensator.hpp"
#include "ExtrusionEntity.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;

template<class T> void bits(T x) {
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof x);
    std::cout << std::hex << u << ' ' << std::dec;
}
int main(int argc,char **argv) {
    std::ios::sync_with_stdio(false);
    PrintConfig c;
    std::string mode=argv[1];
    if(mode=="pa"){
        c.small_area_infill_flow_compensation_model.values={"0,0.1","1,0.3","2,0.9","3,1"};
        SmallAreaInfillFlowCompensator comp(c);
        AdaptivePAInterpolator pa;
        int n;
        while(std::cin>>n){
            std::string line,model;
            std::getline(std::cin,line);
            while(n--){std::getline(std::cin,line);model+=line+"\n";}
            std::cout<<pa.parseAndSetData(model)<<" ";
            double x,y;
            std::cin>>x>>y;
            bits(pa(x,y));bits(comp.modify_flow(x,y,erSolidInfill));
            std::cout<<"P\n";
        }
        return 0;
    }
    int flags=std::atoi(argv[2]);
    c.use_relative_e_distances.value=bool(flags&1);
    c.spiral_mode_smooth.value=bool(flags&2);
    c.high_precision_gcode.value=bool(flags&4);
    std::string s((std::istreambuf_iterator<char>(std::cin)),{});
    if(mode=="reader"){
        GCodeReader r; r.apply_config(c);
        r.parse_buffer(s,[](GCodeReader &r,const GCodeReader::GCodeLine &l){
            std::cout<<l.cmd()<<" "<<l.has_unknown_axis()<<" ";
            for(int i=0;i<NUM_AXES;i++)if(l.has(Axis(i))){std::cout<<i<<"=";bits(l.precise_value(Axis(i)));}
            bits(l.dist_XY(r));bits(l.dist_Z(r));bits(l.dist_E(r));
            std::cout<<l.travel()<<l.extruding(r)<<l.retracting(r)<<"\n";
        });
        return 0;
    }
    SpiralVase vase(c);vase.set_max_xy_smoothing(0.8f);
    size_t start=0,idx=0;
    while(start<s.size()){
        size_t end=s.find(";LAYER_CHANGE",start+1);
        vase.enable(idx++>0);
        std::cout<<vase.process_layer(s.substr(start,end-start),end==std::string::npos);
        start=end;
    }
}
