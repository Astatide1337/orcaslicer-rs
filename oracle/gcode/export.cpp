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
    std::string input(std::istreambuf_iterator<char>(std::cin),{});
    std::ofstream(argv[2],std::ios::binary)<<input;
    GCodeProcessor p;
    p.set_print(&print);
    p.apply_config(c);
    p.initialize(argv[2]);
    p.initialize_result_moves();
    p.process_buffer(input);
    p.finalize(true);
    auto &r=p.get_result();
    std::ifstream out(argv[2],std::ios::binary);
    std::cout<<out.rdbuf()<<"\nENDS\n";
    for(auto x:r.lines_ends)std::cout<<x<<' ';
    std::cout<<"\nIDS\n";
    for(auto &m:r.moves)std::cout<<m.gcode_id<<' ';
    std::cout<<"\n";
}
