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
    bool rack=argc>5 && std::string(argv[5])=="rack";
    if(argc>5&&!rack)c.printer_model.value="Elegoo Centauri Carbon 2";
    GCodeProcessor::s_IsBBLPrinter=argc>3;
    if(argc>4){c.filament_diameter.values={1.75,1.75};c.filament_map.values={1,1};}
    c.gcode_flavor.value=GCodeFlavor(std::atoi(argv[1]));
    c.machine_max_junction_deviation.values={0.017};
    c.temperature_vitrification.values={30};c.nozzle_hrc.value=15;c.required_nozzle_HRC.values={35};
    if(rack){
        c.nozzle_diameter.values={0.4,0.4};c.nozzle_volume.values={70,80};c.filament_map.values={1,2};
        c.machine_load_filament_time.value=12.3;c.machine_unload_filament_time.value=7.8;c.machine_tool_change_time.value=1.2;
        c.extruder_max_nozzle_count.values={1,2};c.extruder_offset.values={{0.,0.},{0.,0.}};
        c.extruder_type.values={0,0};c.printer_extruder_variant.values={"Direct Drive Standard","Direct Drive Standard"};c.printer_extruder_id.values={1,2};
        c.machine_max_speed_x.values={300,200,16,12};c.machine_max_acceleration_x.values={500,300,90,60};
    }
    GCodeProcessor p;
    if(std::string(argv[1])=="file"){
        GCodeProcessor::s_IsBBLPrinter=true;
        p.process_file(argv[3]);
    } else {
    p.apply_config(c);
    if(std::string(argv[1])!="bench"){
        c.bed_exclude_volumes.value="0.1..3;10x10,150x10,150x150,10x150";
        p.configure_exclusion_volume_path_check(c);
    }
    p.initialize("");
    p.initialize_result_moves();
    if(rack){
        using namespace MultiNozzleUtils;
        std::vector<NozzleInfo> list(3);
        for(int i=0;i<3;++i){
            list[i].diameter="0.4";list[i].volume_type=NozzleVolumeType::nvtStandard;
            list[i].extruder_id=i>0;list[i].group_id=i;
        }
        auto group=LayeredNozzleGroupResult::create(std::vector<int>{0,1},list,std::vector<unsigned int>{0,1});
        auto ctx=std::make_shared<LayeredNozzleGroupResult>(group.value());
        p.initialize_from_context(ctx);
        p.result().nozzle_group_result=ctx;
    }
    p.process_buffer(std::string(std::istreambuf_iterator<char>(std::cin),{}));
    p.finalize(false);
    }
    const auto &r=p.get_result();
    if(std::string(argv[1])=="bench"){bits(r.moves.size());bits(r.print_statistics.modes[0].time);return 0;}
    bits(r.printable_height);bits(r.z_offset);bits(r.belt_tilt_angle);bits(r.belt_z_origin);bits(r.machine_frame_transform_active);
    bits(r.spiral_vase_mode);bits(r.filaments_count);bits(r.backtrace_enabled);bits(uint32_t(r.bed_type));
    for(int i=0;i<3;++i){
        auto it=r.skippable_part_time.find(SkipType(i));bits(it==r.skippable_part_time.end()?0.f:it->second);
    }
    std::cout<<"D\n";
    for(auto *v:{&r.printable_area,&r.bed_exclude_area,&r.wrapping_exclude_area}){
        for(auto &pt:*v){bits(pt.x());bits(pt.y());}std::cout<<"A\n";
    }
    std::cout<<r.settings_ids.print<<"|"<<r.settings_ids.printer<<"|";
    for(auto &v:r.settings_ids.filament)std::cout<<v<<"|";
    for(auto &v:r.extruder_colors)std::cout<<v<<"|";
    std::cout<<"\n";
    for(auto *v:{&r.filament_diameters,&r.filament_densities,&r.filament_costs}){
        for(float x:*v)bits(x);std::cout<<"F\n";
    }
    for(auto *v:{&r.required_nozzle_HRC,&r.filament_vitrification_temperature,&r.printer_extruder_id}){
        for(int x:*v)bits(x);std::cout<<"I\n";
    }
    for(auto x:r.nozzle_type)bits(uint32_t(x));
    std::cout<<"N\n";
    for(auto x:r.extruder_types)bits(uint32_t(x));
    std::cout<<"X\n";
    for(auto &x:r.printer_extruder_variant)std::cout<<x<<"|";
    std::cout<<"\n";
    auto pos=p.get_current_position();
    for(int i=0;i<3;i++){bits(pos.position[i]);bits(pos.axis_known[i]);}
    bits(r.exclusion_volume_path_checked);
    if(r.exclusion_volume_path_conflict){
        bits(r.exclusion_volume_conflict_gcode_id);bits(r.exclusion_volume_conflict_move_id);
        bits(uint32_t(r.exclusion_volume_conflict_move_type));bits(r.exclusion_volume_conflict_extruder_id);
        bits(r.exclusion_volume_conflict_region_id);bits(r.exclusion_volume_conflict_used_unknown_z);
    }
    std::cout<<"P\n";
    for(auto &m:r.print_statistics.modes){
        for(auto &v:m.custom_gcode_times){bits(uint32_t(v.first));bits(v.second.first);bits(v.second.second);}
        std::cout<<"K\n";
    }
    for(auto &v:r.custom_gcode_per_print_z){
        bits(v.print_z);bits(uint32_t(v.type));bits(v.extruder);std::cout<<v.color<<"|"<<v.extra<<"\n";
    }
    if(!r.lines_ends.empty()){
        for(auto n:r.lines_ends)bits(n);
        std::cout<<"E\n";
    }
    if(std::string(argv[1])!="file"){
        p.check_multi_extruder_gcode_valid(2,{{0,0},{120,0},{120,120},{0,120}},3,{},{{Polygon({Point(0,0),Point(200000000,0),Point(200000000,200000000),Point(0,200000000)})},{}},{1,2},{1,2},{{1},{0}});
        bits(r.gcode_check_result.error_code);
        for(auto m:r.limit_filament_maps)bits(m);
        for(auto map:{r.gcode_check_result.print_area_error_infos,r.gcode_check_result.print_height_error_infos}){
            for(auto &[e,pairs]:map)for(auto &[f,o]:pairs){bits(e);bits(f);bits(o);}
            std::cout<<"L\n";
        }
    }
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
    for(const auto *map:{&s.model_volumes_per_extruder,&s.wipe_tower_volumes_per_extruder,&s.support_volumes_per_extruder,&s.flush_per_filament}){
        for(auto &a:*map){bits(uint32_t(a.first));bits(a.second);}
        std::cout<<"F\n";
    }
    for(double x:s.volumes_per_color_change)bits(x);
    std::cout<<"C\n";
    for(auto &a:s.used_filaments_per_role){bits(uint32_t(a.first));bits(a.second.first);bits(a.second.second);}
    std::cout<<"R\n";
    bits(s.total_filament_changes);bits(s.total_flush_filament_changes);bits(s.total_extruder_changes);
    bits(s.total_filament_load_time);bits(s.total_filament_unload_time);bits(s.total_tool_change_time);
    bits(s.total_travel_moves);bits(s.total_seam_gap_distance);bits(s.total_seam_scarf_distance);
    std::cout<<"S\n";
    for(auto &m:r.plate_mass.printed_up_to_layer){
        bits(m.mass);bits(m.volume);
        for(auto &v:{m.moment,m.second,m.cross})for(int j=0;j<3;j++)bits(v[j]);
        std::cout<<"L\n";
    }
    if(!r.plate_mass.printed_up_to_layer.empty()){
        for(auto &v:{r.plate_mass.box.min,r.plate_mass.box.max})for(int j=0;j<3;j++)bits(v[j]);
        std::cout<<"B\n";
    }
    for(auto &w:r.warnings){
        std::cout<<w.level<<" "<<w.msg<<" "<<w.error_code;
        for(auto &p:w.params)std::cout<<" "<<p;
        std::cout<<"\n";
    }
}
