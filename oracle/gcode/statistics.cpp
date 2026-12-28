#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCode/GCodeProcessor.hpp"
#include "GCode/GCodeStatistics.hpp"
#include "Utils.hpp"
#include "GCode/ThumbnailData.hpp"
#include <nlohmann/json.hpp>
#include <fstream>
#include <iomanip>
using namespace Slic3r;
int main(int argc,char **argv){
    set_resources_dir(argv[4]);
    if(argc==6){
        PlateBBoxData plate; plate.first_layer_time=1.25f;
        plate.bbox_objs.push_back({7,{1.5,2.5,4.5,6.5},12.3f,0.2f,"test"});
        nlohmann::json j;plate.to_json(j);
        std::ofstream(argv[5])<<j.dump();
    }
    GCodeProcessor proc;
    proc.process_file(argv[1]);
    const auto &r=proc.get_result();
    const auto &s=r.print_statistics;
    std::ofstream o(argv[2]);
    // Round-trip inputs to statistics independently of the processor.
    o<<std::setprecision(17);
    o<<s.modes[0].time<<" "<<s.modes[0].prepare_time<<" "<<s.total_travel_distance<<" "<<s.total_filament_changes<<"\n";
    for(const auto *v:{&r.filament_diameters,&r.filament_densities,&r.filament_costs}){
        o<<v->size();for(auto x:*v)o<<" "<<x;o<<"\n";
    }
    for(const auto *v:{&s.total_volumes_per_extruder,&s.model_volumes_per_extruder,&s.support_volumes_per_extruder,&s.wipe_tower_volumes_per_extruder,&s.flush_per_filament}){
        o<<v->size();for(auto [k,x]:*v)o<<" "<<k<<" "<<x;o<<"\n";
    }
    o<<r.object_masses.size()<<"\n";
    for(size_t i=0;i<r.object_masses.size();++i){
        auto &m=r.object_masses[i];auto p=m.total();
        auto t=i<r.support_masses.size()?r.support_masses[i].total():GCodeProcessorResult::ObjectMass::Sum{};
        o<<m.instance<<" "<<p.volume<<" "<<p.mass<<" "<<t.volume<<" "<<t.mass<<" "<<m.name<<"\n";
    }
    for(auto &m:r.moves)o<<m.layer_id<<" "<<int(m.type)<<" "<<int(m.extrusion_role)<<" "<<int(m.extruder_id)<<" "<<m.position.z()<<" "<<m.delta_extruder<<" "<<m.time[0]<<" "<<m.internal_only<<"\n";
    std::ofstream(argv[3])<<gcode_statistics_json(r);
}
