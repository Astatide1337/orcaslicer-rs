// What Plater::export_stl writes for one object with FFF settings (mesh_to_export_fff_no_boolean, which is a lambda
// of the window and is copied here). With ORCA_JOIN set, what combine_mesh_fff gives for "Mesh boolean" instead. Arguments: the output file, then for each part "model" or "negative", an STL file
// centred on the origin, and nine numbers: offset, rotation in radians and scale with its mirroring.
#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "libslic3r/Model.hpp"
#include "libslic3r/CSGMesh/ModelToCSGMesh.hpp"
#include "libslic3r/CSGMesh/PerformCSGMeshBooleans.hpp"
#include <cstdio>
#include <string>

using namespace Slic3r;

int main(int argc, char** argv)
{
    Model model;
    ModelObject* mo = model.add_object();
    for (int i = 2; i + 10 < argc; i += 11) {
        TriangleMesh stl;
        if (!stl.ReadSTLFile(argv[i + 1])) return 1;
        ModelVolume* v = mo->add_volume(std::move(stl));
        v->name = std::string(argv[i + 1]).substr(std::string(argv[i + 1]).rfind('/') + 1);
        v->set_type(std::string(argv[i]) == "negative" ? ModelVolumeType::NEGATIVE_VOLUME : ModelVolumeType::MODEL_PART);
        double n[9];
        for (int k = 0; k < 9; ++k) n[k] = std::stod(argv[i + 2 + k]);
        Geometry::Transformation t = v->get_transformation();
        t.set_offset({n[0], n[1], n[2]});
        t.set_rotation(Vec3d(n[3], n[4], n[5]));
        t.set_scaling_factor({std::abs(n[6]), std::abs(n[7]), std::abs(n[8])});
        t.set_mirror({n[6] < 0 ? -1. : 1., n[7] < 0 ? -1. : 1., n[8] < 0 ? -1. : 1.});
        v->set_transformation(t);
    }
    TriangleMesh mesh;
    std::vector<csg::CSGPart> csgmesh;
    if (getenv("ORCA_JOIN")) {
        csg::model_to_csgmesh(*mo, Transform3d::Identity(), std::back_inserter(csgmesh),
                              csg::mpartsPositive | csg::mpartsNegative);
        auto [reason, name, at] = csg::check_csgmesh_booleans(range(csgmesh));
        const char* reasons[] = {"OK", "Empty", "NotBoundAVolume", "SelfIntersect", "NoIntersection"};
        if (reason != csg::BooleanFailReason::OK) {
            std::printf("%s(\"%s\")\n", reasons[int(reason)], name.c_str());
        } else {
            try {
                mesh = MeshBoolean::mcut::mcut_to_triangle_mesh(*csg::perform_csgmesh_booleans_mcut(range(csgmesh)));
            } catch (...) {}
            std::puts(mesh.empty() ? "Unknown" : "joined");
        }
        if (mesh.empty())
            for (const ModelVolume* v : mo->volumes)
                if (v->is_model_part()) {
                    TriangleMesh vol_mesh(v->mesh());
                    vol_mesh.transform(v->get_matrix(), true);
                    mesh.merge(vol_mesh);
                }
        store_stl(argv[1], &mesh, true);
        return 0;
    }
    csg::model_to_csgmesh(*mo, Transform3d::Identity(), std::back_inserter(csgmesh),
                          csg::mpartsPositive | csg::mpartsNegative | csg::mpartsDoSplits);
    auto csgrange = range(csgmesh);
    if (csg::is_all_positive(csgrange)) {
        mesh = TriangleMesh{csg::csgmesh_merge_positive_parts(csgrange)};
        std::puts("merged");
    } else if (std::get<2>(csg::check_csgmesh_booleans(csgrange)) == csgrange.end()) {
        try {
            auto cgalm = csg::perform_csgmesh_booleans(csgrange);
            mesh = MeshBoolean::cgal::cgal_to_triangle_mesh(*cgalm);
            std::puts("boolean");
        } catch (...) {}
    }
    if (mesh.empty()) {
        std::puts("failed");
        for (const ModelVolume* v : mo->volumes)
            if (v->is_model_part()) {
                TriangleMesh vol_mesh(v->mesh());
                vol_mesh.transform(v->get_matrix(), true);
                mesh.merge(vol_mesh);
            }
    }
    store_stl(argv[1], &mesh, true);
}
