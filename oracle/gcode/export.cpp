#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCode/GCodeProcessor.hpp"
#include "Print.hpp"
#include "Utils.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <fstream>
using namespace Slic3r;
int main(int argc,char**argv){
    boost::log::core::get()->set_logging_enabled(false);
    set_resources_dir(argv[1]);
    Print print;
    PrintConfig c;
    int flags=std::atoi(argv[3]);
    GCodeProcessor::s_IsBBLPrinter=flags&1;
    c.gcode_flavor.value=(flags&2)?gcfKlipper:gcfMarlinFirmware;
    c.disable_m73.value=flags&4;
    c.filament_diameter.values={1.75,1.75};
    c.filament_density.values={1.245,1.32};
    c.filament_cost.values={26.1,24.7};
    c.filament_map.values={1,1};
    if(flags&8){
        c.enable_pre_heating.value=true;
        c.nozzle_temperature.values={220,240};c.nozzle_temperature_initial_layer.values={225,245};
        c.filament_pre_cooling_temperature.values={180,190};c.filament_preheat_temperature_delta.values={5,10};
        c.hotend_heating_rate.values={3,5};c.hotend_cooling_rate.values={2,3};c.physical_extruder_map.values={1,0};
        c.extruder_max_nozzle_count.values={1,2};
    }
    if(flags&16){
        c.ooze_prevention.value=true;c.single_extruder_multi_material.value=false;
        c.preheat_time.value=45;c.preheat_steps.value=3;
    }
    std::string input(std::istreambuf_iterator<char>(std::cin),{});
    std::ofstream(argv[2],std::ios::binary)<<input;
    GCodeProcessor p;
    p.set_print(&print);
    p.apply_config(c);
    p.initialize(argv[2]);
    p.initialize_result_moves();
    p.process_buffer(input);
    if(flags&8){
        using namespace MultiNozzleUtils;
        std::vector<NozzleInfo> list(2);
        for(int i=0;i<2;++i){
            list[i].diameter="0.4";list[i].volume_type=NozzleVolumeType::nvtStandard;
            list[i].extruder_id=i;list[i].group_id=i;
        }
        auto group=LayeredNozzleGroupResult::create(std::vector<int>{0,1},list,std::vector<unsigned int>{0,1});
        p.result().nozzle_group_result=std::make_shared<LayeredNozzleGroupResult>(group.value());
    }
    p.finalize(true);
    auto &r=p.get_result();
    std::ifstream out(argv[2],std::ios::binary);
    std::cout<<out.rdbuf()<<"\nENDS\n";
    for(auto x:r.lines_ends)std::cout<<x<<' ';
    std::cout<<"\nIDS\n";
    for(auto &m:r.moves)std::cout<<m.gcode_id<<' ';
    std::cout<<"\n";
}
