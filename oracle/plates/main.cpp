#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/Model.hpp"
#include "libslic3r/GCode/GCodeProcessor.hpp"
#include <boost/log/core.hpp>
#include "libslic3r/BuildVolume.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include <iostream>
using namespace Slic3r;
int main(){
 boost::log::core::get()->set_logging_enabled(false);
 int n,m,edge,below,ignore;
 double h;
 while(std::cin>>n>>h>>edge>>below>>ignore){
    Vec2ds shape(n);
    for(auto &p:shape) std::cin>>p.x()>>p.y();
    std::cin>>m;
    std::vector<Vec2ds> areas(m,Vec2ds(4));
    std::vector<double> heights(m);
    for(int i=0;i<m;i++){
        for(auto &p:areas[i]) std::cin>>p.x()>>p.y();
        std::cin>>heights[i];
    }
    BuildVolume bed(shape,h,areas,heights);
    if(edge>=0) bed.set_open_edge(BedOpenEdge{edge/2,bool(edge%2)});
    indexed_triangle_set mesh;
    BoundingBoxf3 box;
    for(int i=0;i<4;i++){
        Vec3f p; std::cin>>p.x()>>p.y()>>p.z();
        mesh.vertices.emplace_back(p);
        box.merge(p.cast<double>());
    }
    mesh.indices={{0,1,2},{1,2,3},{0,1,3},{0,2,3}};
    auto t=Transform3f::Identity();
    std::vector<bool> a,b;
    std::cout<<int(bed.type())<<' '<<int(bed.object_state(mesh,t,below,ignore))<<' '<<int(bed.volume_state_bbox(box,ignore))<<' '<<int(bed.check_object_state_with_extruder_areas(mesh,t,a))<<' '<<int(bed.check_volume_bbox_state_with_extruder_areas(box,b));
    for(bool v:a)std::cout<<' '<<v;
    for(bool v:b)std::cout<<' '<<v;
    GCodeProcessorResult paths;
    for(int j=0;j<4;j++){
        auto &move=paths.moves.emplace_back();
        move.type=EMoveType::Extrude;
        move.width=0.4f;move.height=0.2f;
        move.position=mesh.vertices[j];
        if(j==2)move.extrusion_role=erCustom;
    }
    std::cout<<' '<<bed.all_paths_inside(paths,box,ignore);
    Model model;
    auto *obj=model.add_object();
    obj->add_volume(TriangleMesh(its_make_cube(16.,12.,10.)));
    for(int j=0;j<2;j++){
        auto *inst=obj->add_instance();
        Transform3d tr=Transform3d::Identity();
        tr.translation()=mesh.vertices[j].cast<double>();
        tr(0,0)=tr(1,1)=0.8;tr(0,1)=-0.6;tr(1,0)=0.6;
        inst->set_transformation(Geometry::Transformation(tr));
        inst->printable=j==0||below;
    }
    std::cout<<' '<<model.update_print_volume_state(bed);
    for(auto *inst:obj->instances)std::cout<<' '<<int(inst->print_volume_state)<<' '<<inst->is_printable();
    std::cout<<'\n';
 }
}
