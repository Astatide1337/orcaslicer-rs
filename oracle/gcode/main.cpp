#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCodeWriter.hpp"
#include "Extruder.hpp"
#include "GCode/BeltKinematics.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
static void bits(double x) {
    uint64_t u;
    std::memcpy(&u,&x,sizeof u);
    std::cout << std::hex << u << ' ' << std::dec;
}
int main() {
    int count;
    std::cin >> count;
    PrintConfig c;
    while(count--) {
        int axis,rx,ry,rz;
        bool world,decouple;
        Vec3d p;
        std::cin >> axis >> world >> decouple >> c.belt_slice_rotation_angle.value
                 >> c.belt_frame_tilt_angle.value >> rx >> ry >> rz >> p.x() >> p.y() >> p.z();
        c.belt_printer.value=true;
        c.belt_slice_rotation.value=BeltRotationAxis(axis);
        c.belt_frame_tilt_decouple.value=decouple;
        BeltKinematics belt(c,world);
        CartesianKinematics cart;
        for(MachineKinematics *k:std::array<MachineKinematics*,2>{&cart,&belt}) {
            k->set_axis_remap(rx,ry,rz);
            k->set_build_volume_max({250,300,350});
            auto v=k->to_machine(p);
            bits(v.x()); bits(v.y()); bits(v.z());
            std::cout << k->must_emit_all_axes() << k->supports_arc_moves();
        }
        MachineFrameTransform frame;
        frame.init_from_config(c);
        auto q=frame.apply_inverse(p);
        bits(q.x()); bits(q.y()); bits(q.z());
        std::cout << "K\n";
    }
    bool shared, relative;
    int n;
    while (std::cin >> shared >> relative >> n) {
        GCodeConfig config;
        config.use_relative_e_distances.value = relative;
        config.filament_map.values = {1,1,2};
        config.filament_diameter.values = {1.75,2.85};
        config.filament_flow_ratio.values = {0.97,1.02,1.01};
        Extruder tools[] = {{0,&config,shared},{1,&config,shared},{2,&config,shared}};
        // Constructor leaves these local fields uninitialized in shared mode.
        for(auto &t:tools) { t.set_position(0); t.set_retracted(0,0); }
        while(n--) {
            int i; char op; double x,y; bool high;
            std::cin >> i >> op >> x >> y >> high;
            auto &e = tools[i];
            double d = 0;
            switch(op) {
                case 'e': d=e.extrude(x); break;
                case 'r': d=e.retract(x,y); break;
                case 'u': d=e.unretract(); break;
                case 'z': e.reset_E(); break;
                case 's': e.set_retracted(x,y); break;
                case 'p': e.set_position(x); break;
                case 'c': e.set_config_index(int(x)); break;
                case 'a': e.reset(); break;
            }
            bits(d);
            for(auto &t:tools) {
                bits(t.E()); bits(t.position()); bits(t.retracted()); bits(t.restart_extra());
                bits(t.used_filament()); bits(t.extruded_volume()); bits(t.e_per_mm3());
            }
            auto v=e.E_to_emit(high,y);
            bits(v);
            GCodeG1Formatter f(high);
            f.emit_xy({x,y}); f.emit_e(v); f.emit_f(x);
            std::cout << f.string();
        }
    }
}
