#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCode/GCodeProcessor.hpp"
#include "Utils.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
template<class T> void bits(T x) {
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof x);
    std::cout<<std::hex<<u<<' '<<std::dec;
}
int main(int argc,char**argv){
    boost::log::core::get()->set_logging_enabled(false);
    set_resources_dir(argv[2]);
    PrintConfig c;
    GCodeProcessor::s_IsBBLPrinter=argc>3;
    if(argc>4){c.filament_diameter.values={1.75,1.75};c.filament_map.values={1,1};}
    c.gcode_flavor.value=GCodeFlavor(std::atoi(argv[1]));
    c.machine_max_junction_deviation.values={0.017};
    GCodeProcessor p;
    p.apply_config(c);
    p.initialize("");
    p.initialize_result_moves();
    p.process_buffer(std::string(std::istreambuf_iterator<char>(std::cin),{}));
    p.finalize(false);
    const auto &r=p.get_result();
    for(auto &v:r.moves){
        bits(v.gcode_id);bits(uint32_t(v.type));bits(uint32_t(v.extrusion_role));bits(v.extruder_id);bits(v.cp_color_id);
        for(float x:{v.position.x(),v.position.y(),v.position.z(),v.delta_extruder,v.feedrate,v.actual_feedrate,v.width,v.height,v.mm3_per_mm,v.travel_dist,v.fan_speed,v.temperature,v.pressure_advance,v.acceleration,v.jerk,v.time[0],v.time[1],v.layer_duration})bits(x);
        bits(v.layer_id);bits(v.internal_only);bits(v.object_label_id);bits(v.print_z);
        std::cout<<"M\n";
    }
    for(auto &m:r.print_statistics.modes){bits(m.time);bits(m.prepare_time);}
    bits(r.initial_layer_time);bits(r.print_statistics.total_travel_distance);
    std::cout<<"T\n";
    auto &s=r.print_statistics;
    for(auto &a:s.total_volumes_per_extruder){bits(uint32_t(a.first));bits(a.second);}
    std::cout<<"V\n";
}
