#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCodeWriter.hpp"
#include "Extruder.hpp"
#include <iostream>
using namespace Slic3r;

int main(){
    int flavor, flags, n;
    while(std::cin >> flavor >> flags >> n){
        PrintConfig c;
        c.gcode_flavor.value = GCodeFlavor(flavor);
        c.use_relative_e_distances.value = flags&1;
        c.single_extruder_multi_material.value = bool(flags&2);
        c.high_precision_gcode.value = bool(flags&4);
        c.use_firmware_retraction.value = bool(flags&8);
        c.manual_filament_change.value = bool(flags&16);
        c.auxiliary_fan.value = bool(flags&32);
        c.part_cooling_fan_min_pwm.value = 19;
        c.filament_map.values = {1,1,2};
        c.retraction_length.values = {0.7,0.4};
        c.retract_restart_extra.values = {0.013};
        c.retract_before_wipe.values = {40};
        GCodeWriter w;
        w.apply_print_config(c);
        w.set_extruders({0,1,2});
        w.set_is_bbl_machine(flags&64);
        if(flags&128) w.set_axis_remap(1,3,2);
        std::cout << w.preamble() << w.toolchange(0,-1);
        while(n--){
            char op; int i; bool b; double x,y,z;
            std::cin >> op >> i >> b >> x >> y >> z;
            switch(op){
                case 'e':std::cout<<w.extrude_to_xy({x,y},z,"move",b);break;
                case 'v':std::cout<<w.extrude_to_xyz({x,y,z},x,"",b);break;
                case 'a':std::cout<<w.extrude_arc_to_xy({x,y},{0.1,-0.2},z,b,"arc");break;
                case 't':std::cout<<w.toolchange(i,-1);break;
                case 's':std::cout<<w.set_speed(1000+x,"speed",";marker");break;
                case 'f':std::cout<<w.set_fan(i*5)<<w.set_additional_fan(i*5)<<w.set_exhaust_fan(i*5);break;
                case 'p':std::cout<<w.set_pressure_advance(z,i-1);break;
                case 'r':std::cout<<w.retract(b,z);break;
                case 'u':std::cout<<w.unretract(z);break;
                case 'z':std::cout<<w.reset_e(b);break;
                case 'h':std::cout<<w.set_temperature(200+i,b,i)<<w.set_bed_temperature(60+i,b)<<w.set_chamber_temperature(40+i,b);break;
                case 'q':w.force_standard_precision(b);break;
                case 'm':std::cout<<w.update_progress(98+i,100,b);break;
            }
        }
        std::cout << w.postamble();
    }
}
