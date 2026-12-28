"""Compile the headless calculation directly from the read-only GUI source."""
from pathlib import Path
import sys

src = Path(sys.argv[1]) / "slic3r/GUI/PartPlate.cpp"
cpp = src.read_text()
hpp = src.with_suffix(".hpp").read_text()
def function(text, start):
    i = text.index(start)
    return text[i:text.index("\n}", i)+2]

print("""
#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "PrintConfig.hpp"
#include "FilamentMixer.hpp"
#include "CustomGCode.hpp"
#include <boost/log/core.hpp>
#include "Print.hpp"
#include "GCode/WipeTowerEstimate.hpp"
#include "GCode/WipeTower.hpp"
#include "GCode/WipeTower2.hpp"
#include <iostream>
using namespace Slic3r;
""")
print(function(hpp, "inline int compute_colum_count"))
print(function(hpp, "struct WipeTowerRelocation")+";")
print(next(line for line in cpp.splitlines() if line.startswith("static const double LOGICAL_PART_PLATE_GAP")))
print("""
struct PartPlateList {
 int m_plate_width, m_plate_depth;
 double plate_stride_x();
 double plate_stride_y();
 Vec2d compute_shape_position(int,int);
};
""")
for name in ["double PartPlateList::plate_stride_x", "double PartPlateList::plate_stride_y", "Vec2d PartPlateList::compute_shape_position"]:
    print(function(cpp, name))
print("""
struct PartPlate {
 Model *m_model;
 int m_plate_index;
 std::set<std::pair<int,int>> obj_to_instance_set{{0,0}};
 bool valid_instance(int,int) const {return true;}
 std::vector<int> get_extruders_under_cli(bool,DynamicPrintConfig&,bool) const;
};
""")
print(cpp[cpp.index("static int filament_slot_count"):cpp.index("std::vector<int> PartPlate::get_extruders(bool")])
print(function(cpp,"std::vector<int> PartPlate::get_extruders_under_cli"))
body = function(cpp, "arrangement::ArrangePolygon PartPlate::estimate_wipe_tower_polygon")
print("""
uint64_t bits(double v){uint64_t b;memcpy(&b,&v,8);return b;}
int main(){
 boost::log::core::get()->set_logging_enabled(false);
 int n,i,w,h,slots,angle,px,py,width,prime,brim,height;
 while(std::cin>>n>>i>>w>>h>>slots>>angle>>px>>py>>width>>prime>>brim>>height){
    PartPlateList list{w,h};
    auto origin=list.compute_shape_position(i,compute_colum_count(n));
    Vec3d m_origin(origin.x(),origin.y(),0);
    BoundingBoxf3 m_bounding_box(m_origin,m_origin+Vec3d(w,h,0));
    int m_width=w,m_depth=h,plate_index=i;
    WipeTowerRelocation result,*relocation=&result;
    DynamicPrintConfig config;
    auto set=[&](const char *key,int v){config.set_deserialize_strict(key,std::to_string(v));};
    set("wipe_tower_x",px);set("wipe_tower_y",py);set("wipe_tower_rotation_angle",angle);
    set("prime_tower_width",width);set("prime_volume",prime);set("prime_tower_brim_width",brim);
    set("purge_in_prime_tower",0);
    std::vector<unsigned> ids;
    for(int k=0;k<slots;++k)ids.push_back(k);
    const auto footprint=estimate_wipe_tower_footprint(config,resolve_wipe_tower_type(config),ids,0.2,height);
    Vec3d wt_size,wt_pos;
    auto wipe_tower_obstacles=[](const auto&){return Polygons{BoundingBox(Point(20000000,20000000),Point(85000000,85000000)).polygon()};};
""")
print(body[body.index("float x ="):body.index("const WipeTowerFootprint footprint")])
print(body[body.index("wt_size ="):body.index("arrangement::ArrangePolygon wipe_tower_ap")])
print(body[body.index("Polygon ap("):body.index("wipe_tower_ap.bed_idx")])
print("""
    std::cout<<compute_colum_count(n)<<' '<<bits(origin.x())<<' '<<bits(origin.y())<<' '<<bits(wt_pos.x())<<' '<<bits(wt_pos.y())<<' '<<bits(wt_size.x())<<' '<<bits(wt_size.y())<<' '<<bits(wt_size.z())<<' '<<bits(wp_brim_width)<<' '<<result.moved<<' '<<result.overlaps_objects;
    Model model;
    auto *o=model.add_object();
    auto *v=o->add_volume(TriangleMesh(its_make_cube(10.,10.,10.)));
    o->add_instance()->printable=height%8!=0;
    o->config.set("extruder",height%8);
    v->config.set("extruder",width%8);
    v->config.set("top_surface_filament_id",prime%8);
    o->config.set("inner_wall_filament_id",m_width%8);
    o->config.set("support_filament",h%8);
    set("enable_support",i%2);set("raft_layers",n%2);set("support_interface_filament",width%6);
    set("outer_wall_filament_id",height%6);set("sparse_infill_filament_id",prime%6);
    config.set_key_value("filament_colour",new ConfigOptionStrings(std::vector<std::string>(slots,"#FFFFFF")));
    PartPlate plate{&model,i};
    auto tools=plate.get_extruders_under_cli(true,config,true);
    std::cout<<' '<<tools.size();
    for(int tool:tools)std::cout<<' '<<tool;
    for(auto p:ap.points)std::cout<<' '<<p.x()<<' '<<p.y();
    std::cout<<'\\n';
 }
}
""")
