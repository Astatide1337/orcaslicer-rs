#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/CutUtils.hpp"
#include <boost/log/core.hpp>
#include <iostream>
using namespace Slic3r;
using namespace Slic3r::Geometry;

// The rendered object is a 20 mm cube, sliced through its centre.
struct Cube {
    Cube* object_clipper() { return this; }
    int is_projection_inside_cut(Vec3d p) { return std::abs(p.x()) <= 10 && std::abs(p.y()) <= 10 ? 0 : -1; }
    bool valid() { return false; }
    const std::vector<size_t>* get_ignored_contours_ptr() { return nullptr; }
};
struct GLGizmoCut3D {
    Cube m_part_selection, *m_c = &m_part_selection;
    Transform3d m_rotation_m = Transform3d::Identity();
    BoundingBoxf3 m_bounding_box{Vec3d(-10,-10,-10),Vec3d(10,10,10)};
    struct { int outside_cut_contour=0, outside_bb=0; bool is_overlap=false; } m_info_stats;
    float m_snap_space_proportion=.3f, m_snap_bulge_proportion=.15f;
    indexed_triangle_set get_connector_mesh(CutConnectorAttributes);
    bool is_outside_of_cut_contour(size_t,const CutConnectors&,Vec3d);
    bool is_conflict_for_connector(size_t,const CutConnectors&,Vec3d);
    struct Shapes {
        GLGizmoCut3D* tool;
        struct Shape { struct { TriangleMesh mesh; BoundingBoxf3 get_bounding_box() const { return mesh.bounding_box(); } } model; };
        Shape operator[](CutConnectorAttributes a) { return {{TriangleMesh(tool->get_connector_mesh(a))}}; }
    } m_shapes{this};
};
// CONNECTOR_METHODS
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    int shape;
    double x,y;
    float r,h;
    while(std::cin>>shape>>x>>y>>r>>h){
        GLGizmoCut3D tool;
        CutConnectors pins;
        auto add=[&](Vec3d p,float radius,float height) {
            pins.emplace_back(p,Transform3d::Identity(),radius,height,0,.1f,0,
                CutConnectorAttributes(CutConnectorType::Plug,CutConnectorStyle::Prism,CutConnectorShape(shape)));
        };
        add(Vec3d(-4,0,0),1.25f,3);
        add(Vec3d(x,y,0),r,h);
        std::cout<<tool.is_conflict_for_connector(1,pins,pins[1].pos)<<"\n";
    }
}
