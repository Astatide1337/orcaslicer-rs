#include <boost/log/core.hpp>
#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCodeReader.hpp"
#include "GCode.hpp"
#include "GCode/AdaptivePAProcessor.hpp"
#include "GCode/FanMover.hpp"
#include "GCode/PressureEqualizer.hpp"
#include "GCode/CoolingBuffer.hpp"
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
    boost::log::core::get()->set_logging_enabled(false);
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
    if(mode=="pressure"||mode=="cooling"){
        c.max_volumetric_extrusion_rate_slope.value=2.5;
        c.max_volumetric_extrusion_rate_slope_segment_length.value=2.;
        c.extrusion_rate_smoothing_external_perimeter_only.value=bool(flags&2);
        c.slow_down_for_layer_cooling.values={true};
        c.slow_down_layer_time.values={30.};
        c.slow_down_min_speed.values={10.};
        c.fan_min_speed.values={15};
        c.fan_max_speed.values={85};
        c.auxiliary_fan.value=bool(flags&2);
        c.filament_diameter.values={1.75,1.75};
        // The filter indexes even Bambu firmware commands T1000 and T1100 as tools.
        if(mode=="pressure")c.filament_diameter.values.resize(1101,1.75);
        GCode g;
        g.apply_print_config(c);
        g.writer().set_extruders({0,1});g.writer().init_extruder(0);
        PressureEqualizer pe(c);
        CoolingBuffer cb(g);
        size_t start=0,idx=0;
        while(start<s.size()){
            size_t end=s.find(";LAYER_CHANGE",start+1);
            auto layer=s.substr(start,end-start);
            if(mode=="pressure"){try{std::cout<<pe.process_layer(LayerResult{std::move(layer),idx}).gcode;}catch(const std::exception &e){std::cout<<"ERROR "<<e.what()<<"\n";return 0;}}
            else std::cout<<cb.process_layer(std::move(layer),idx,true);
            start=end;idx++;
        }
        if(mode=="pressure")std::cout<<pe.process_layer(LayerResult::make_nop_layer_result()).gcode;
        return 0;
    }
    if(mode=="adaptive"){
        c.gcode_flavor.value=gcfKlipper;
        c.gcode_comments.value=flags&1;
        c.enable_pressure_advance.values={true,true,false};
        c.adaptive_pressure_advance.values={true,false,true};
        c.adaptive_pressure_advance_model.values={"0.1,1,1000\n0.05,10,1000\n0.07,2,3000\n0.15,12,3000"};
        c.adaptive_pressure_advance_bridges.values={0.02};
        GCode g;
        g.apply_print_config(c);
        AdaptivePAProcessor proc(g);
        std::cout<<proc.process_layer(std::move(s));return 0;
    }
    if(mode=="fan"){
        GCodeWriter w;
        w.apply_print_config(c);
        FanMover fan(w,flags&2?0.8f:0.f,false,flags&1,false,flags&4?0.2f:0.f);
        std::cout<<fan.process_gcode(s,true);return 0;
    }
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
