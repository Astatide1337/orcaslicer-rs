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
static void mesh(const TriangleMesh &m) {
    std::cout << m.its.vertices.size() << ' ' << m.its.indices.size() << ' ';
    for (auto &v:m.its.vertices) for (int i=0;i<3;++i) bits(v[i]);
    for (auto &f:m.its.indices) for (int i=0;i<3;++i) std::cout << f[i] << ' ';
}
static Transform3d read_matrix() {
    Transform3d t=Transform3d::Identity();
    for (int i=0;i<3;++i) for (int j=0;j<4;++j) std::cin >> t(i,j);
    return t;
}
int main(int argc, char **) {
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
            if (argc==1) v->set_material_id("PLA");
            v->set_transformation(read_matrix());
        }
        for (int i=0;i<k;++i) {
            auto *inst=obj->add_instance();
            id(inst);
            inst->set_transformation(Geometry::Transformation(read_matrix()));
        }
        box(obj->raw_mesh_bounding_box());
        box(obj->full_raw_mesh_bounding_box());
        box(obj->raw_bounding_box());
        box(obj->bounding_box_exact());
        box(obj->bounding_box_approx());
        mesh(obj->mesh());
        if (argc>1) {
            ModelObjectPtrs converted;
            obj->convert_units(converted,ConversionType(op%4),op%2 ? std::vector<int>{0} : std::vector<int>{});
            mesh(converted.front()->mesh());
            model.objects.push_back(converted.front());
            ModelObjectPtrs parts;
            obj->split(&parts,false);
            std::cout << parts.size() << ' ';
            for (auto part:parts) mesh(part->mesh());
        }
        if (op==4) {
            obj->merge();
            mesh(obj->raw_mesh());
        }
        CustomGCode::Info info;
        for (int i=0;i<n+k;++i) {
            double z;
            int kind,extruder;
            std::cin >> z >> kind >> extruder;
            info.gcodes.push_back({z, CustomGCode::Type(kind),extruder});
        }
        CustomGCode::check_mode_for_custom_gcode_per_print_z(info);
        std::cout << int(info.mode) << ' ';
        for (auto [z,e]:CustomGCode::custom_tool_changes(info,k)) {
            bits(z);
            std::cout << e << ' ';
        }
        std::cout << "end\n";
    }
}
