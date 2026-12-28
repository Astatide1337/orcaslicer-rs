// Model pulls in NSVGUtils. Supply NanoSVG just as the upstream tests do.
#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/Model.hpp"
#include "libslic3r/CustomGCode.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
template<class T> void bits(T x) {
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof(x));
    std::cout << std::hex << u << std::dec << ' ';
}
static void box(const BoundingBoxf3 &b) {
    for (auto v : {b.min,b.max}) for (auto x:v) bits(x);
}
static Transform3d read_matrix() {
    Transform3d t=Transform3d::Identity();
    for (int i=0;i<3;++i) for (int j=0;j<4;++j) std::cin >> t(i,j);
    return t;
}
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    int n,k,op;
    while (std::cin >> n >> k >> op) {
        Model model;
        size_t base=model.id().id;
        auto id=[&](auto *p){std::cout << p->id().id-base << ' ';};
        auto *material=model.add_material("PLA");
        id(material);
        auto *obj=model.add_object();
        id(obj);
        for (int i=0;i<n;++i) {
            double x,y,z;
            std::cin >> x >> y >> z;
            auto *v=obj->add_volume(TriangleMesh(its_make_cube(x,y,z)),ModelVolumeType(i%3==2));
            id(v);
            for (auto x:v->get_offset()) bits(x);
            v->set_material_id("PLA");
            v->set_transformation(read_matrix());
        }
        for (int i=0;i<k;++i) {
            auto *inst=obj->add_instance();
            id(inst);
            inst->set_transformation(Geometry::Transformation(read_matrix()));
        }
        auto polygon=[](const Polygon& p){
            std::cout << p.points.size() << ' ';
            for(const auto &pt:p.points) std::cout << pt.x() << ' ' << pt.y() << ' ';
        };
        auto axis=Axis(op%3);
        obj->add_instance(Vec3d(4.,-3.,1.),Vec3d(.75,1.5,2.),Vec3d(-.13,.42,.73),Vec3d(-1.,1.,1.));
        bits(obj->min_z());bits(obj->max_z());
        for(int i=0;i<=k;i++){
            auto *inst=obj->instances[i];
            bits(obj->get_instance_min_z(i));bits(obj->get_instance_max_z(i));
            box(obj->instance_convex_hull_bounding_box(size_t(i),op%2));
            auto p=obj->convex_hull_2d(inst->get_matrix());
            polygon(p);inst->transform_polygon(&p);polygon(p);
        }
        obj->center_around_origin(op%2);
        obj->scale(Vec3d(.73,1.2,1.1));
        obj->mirror(axis);
        obj->rotate(.375*(op-2),axis);
        obj->translate_instances(Vec3d(10.,-4.,op%2?-200.:30.));
        obj->ensure_on_bed(op%2);
        for(auto d:obj->origin_translation)bits(d);
        for(auto *inst:obj->instances)for(auto d:inst->get_offset())bits(d);
        box(obj->bounding_box_exact());box(obj->bounding_box_approx());
        for(int i=0;i<n+k;i++){double a,b,c;std::cin>>a>>b>>c;}
        std::cout<<"end\n";
    }
}
