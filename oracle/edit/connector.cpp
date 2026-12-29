#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/CutUtils.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
template<class T> void bits(T x) {
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof(x));
    std::cout << std::hex << u << std::dec << ' ';
}
void matrix(const Transform3d& t) {
    for(int i=0;i<3;i++) for(int j=0;j<4;j++) bits(t(i,j));
}
using namespace Slic3r::Geometry;
struct GLGizmoCut3D {
    float m_snap_space_proportion, m_snap_bulge_proportion;
    indexed_triangle_set get_connector_mesh(CutConnectorAttributes);
    void apply_cut_connectors(ModelObject*,const std::string&);
};
// CONNECTOR_METHODS
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    int type,style,shape,count;
    GLGizmoCut3D tool;
    double x,y,z,angle;
    float radius,height,rt,ht,turn;
    while(std::cin>>type>>style>>shape>>count>>x>>y>>z>>angle>>radius>>height>>rt>>ht>>turn
          >>tool.m_snap_space_proportion>>tool.m_snap_bulge_proportion){
        Model model;
        auto *obj=model.add_object();
        obj->cut_id.increase_connectors_cnt(count);
        obj->cut_connectors.emplace_back(Vec3d(x,y,z),rotation_transform(Vec3d(angle,0,0)),
            radius,height,rt,ht,turn,CutConnectorAttributes(CutConnectorType(type),CutConnectorStyle(style),CutConnectorShape(shape)));
        tool.apply_cut_connectors(obj,"joint");
        const auto *v=obj->volumes.front();
        std::cout<<obj->cut_id.connectors_cnt()<<" "<<v->name<<" "<<int(v->type())<<" "<<int(v->cut_info.connector_type)<<" ";
        bits(v->cut_info.radius_tolerance);bits(v->cut_info.height_tolerance);
        matrix(v->get_matrix());
        auto &m=v->mesh().its;
        std::cout<<m.vertices.size()<<" "<<m.indices.size()<<" ";
        for(auto &p:m.vertices)for(float a:p)bits(a);
        for(auto &f:m.indices)for(int a:f)std::cout<<a<<" ";
        std::cout<<"end\n";
    }
}
