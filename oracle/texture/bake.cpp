#include "libslic3r/TextureBake/TextureBakeMesh.hpp"
#include "libslic3r/TextureBake/TextureBakeSubdivide.hpp"
#include "libslic3r/TextureBake/TextureBakeDisplace.hpp"
#include "libslic3r/TextureBake/TextureBakeRegularize.hpp"
#include "libslic3r/TextureBake/TextureBakeDecimate.hpp"
#include "libslic3r/TextureBake/TextureBakePipeline.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
using namespace Slic3r::TextureBake;
static void bits(float x) {
    uint32_t b;
    std::memcpy(&b, &x, sizeof(b));
    std::cout << " " << b;
}
int main(int argc, char **argv) {
    int mask, cap, fast;
    double length;
    while (std::cin >> mask >> cap >> fast >> length) {
        indexed_triangle_set mesh;
        mesh.vertices.resize(4);
        for (auto &p : mesh.vertices)
            for (int j = 0; j < 3; ++j) std::cin >> p[j];
        mesh.indices = {{0,2,1},{0,1,3},{1,2,3},{2,0,3}};
        std::vector<uint8_t> excluded;
        if (mask >= 0)
            for (int i = 0; i < 4; ++i) excluded.push_back((mask >> i) & 1);
        auto r = subdivide(to_soup(mesh, excluded), length, excluded, fast, cap);
        if (argc > 1 && std::string(argv[1]) == "pipeline") {
            PipelineSettings settings;
            settings.refine_length = length;
            settings.safety_cap = cap;
            settings.flip_edges = false;
            settings.displace.blend_normal_smoothing = 2;
            settings.displace.bottom_angle_limit = 0;
            settings.clamp_below_plate = true;
            DisplaceBounds bounds;
            bounds.min.z() = mesh.vertices.front().z();
            for (auto &v : mesh.vertices) bounds.min.z() = std::min(bounds.min.z(), v.z());
            auto result = run_pipeline(to_soup(mesh, excluded), [](const Vec3f &p, const Vec3f &n, const Vec3f &b) {
                return p.x() * 0.01f + n.y() * 0.15f + b.z() * 0.1f + 0.5f;
            }, settings, bounds, PipelineMode::Bake, excluded);
            r.geometry = std::move(result.geometry);
            r.safety_cap_hit = result.safety_cap_hit;
            r.face_parent_id = std::move(result.face_parent_id);
        } else if (argc > 1 && std::string(argv[1]) == "regularize") {
            RegularizeOptions opts;
            opts.preserve_excluded = fast;
            auto reg = regularize_mesh(r.geometry, r.face_parent_id, length, opts);
            r.geometry = std::move(reg.geometry);
            r.face_parent_id = std::move(reg.face_parent_id);
        } else if (argc > 1 && std::string(argv[1]) == "decimate") {
            auto dec = decimate(r.geometry, r.face_parent_id.size()/2, fast, 0.005, {}, {}, r.face_parent_id);
            r.geometry = std::move(dec.geometry);
            r.face_parent_id = std::move(dec.face_color);
        } else if (argc > 1) {
            DisplaceSettings settings;
            settings.symmetric = fast;
            settings.no_downward_z = (mask & 1) != 0;
            settings.top_angle_limit = mask & 2 ? 45 : 0;
            settings.blend_normal_smoothing = mask & 3;
            r.geometry = apply_displacement(r.geometry, [](const Vec3f &p, const Vec3f &n, const Vec3f &b) {
                return p.x() * 0.01f + n.y() * 0.15f + b.z() * 0.1f + 0.5f;
            }, settings, {});
        }
        std::cout << "@" << r.safety_cap_hit;
        for (int f : r.face_parent_id) std::cout << " " << f;
        for (auto &v : r.geometry.pos) for (int i=0;i<3;++i) bits(v[i]);
        for (auto &v : r.geometry.nrm) for (int i=0;i<3;++i) bits(v[i]);
        for (auto w : r.geometry.exclude_weight) bits(w);
        std::cout << "\n";
    }
}
