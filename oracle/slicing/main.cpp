// Prints everything Slicing.hpp computes for each request of cases.py. Floating
// point numbers are printed as the hexadecimal digits of their bits.
// Model needs it.
#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "Model.hpp"
#include "PrintConfig.hpp"
#include "Slicing.hpp"
#include "TriangleMesh.hpp"
#include <cinttypes>
#include <iostream>
#include <nlohmann/json.hpp>
using namespace Slic3r;
using json = nlohmann::json;

static void put(double v) { uint64_t b; memcpy(&b, &v, 8); printf(" %" PRIx64, b); }
static void put(const char *name, const std::vector<double> &v) { printf(" %s", name); for (double x : v) put(x); }

int main() {
    std::ios::sync_with_stdio(false);
    for (std::string line; std::getline(std::cin, line);) {
        json r = json::parse(line);
        DynamicPrintConfig full = DynamicPrintConfig::full_print_config();
        for (auto &[k, v] : r["config"].items()) full.set_deserialize_strict(k, v.get<std::string>());
        PrintConfig print; print.apply(full, true);
        PrintObjectConfig object; object.apply(full, true);
        Model model;
        ModelObject &o = *model.add_object();
        indexed_triangle_set its;
        for (auto &v : r["vertices"]) its.vertices.emplace_back(v[0].get<float>(), v[1].get<float>(), v[2].get<float>());
        for (auto &f : r["faces"]) its.indices.emplace_back(f[0].get<int>(), f[1].get<int>(), f[2].get<int>());
        o.add_volume(TriangleMesh(std::move(its)));
        Transform3d m = Transform3d::Identity();
        for (int i = 0; i < 12; ++i) m(i / 4, i % 4) = r["matrix"][i].get<double>();
        o.add_instance()->set_transformation(Geometry::Transformation(m));
        for (auto &x : r["ranges"])
            o.layer_config_ranges[{x[0].get<double>(), x[1].get<double>()}].set_key_value("layer_height", new ConfigOptionFloat(x[2].get<double>()));
        auto c = r["compensation"].get<double>();
        SlicingParameters p = SlicingParameters::create_from_config(print, object, r["height"].get<double>(), r["extruders"].get<std::vector<unsigned>>(), Vec3d(1, 1, c));
        printf("%d%d%d%d%d %zu %zu", p.valid, p.first_object_layer_bridging, p.zero_gap_interface_top, p.zero_gap_interface_bottom, p.zero_gap_interface_raft, p.base_raft_layers, p.interface_raft_layers);
        put("p", {p.base_raft_layer_height, p.interface_raft_layer_height, p.contact_raft_layer_height, p.layer_height, p.min_layer_height, p.max_layer_height, p.max_suport_layer_height, p.first_print_layer_height, p.first_object_layer_height, p.gap_raft_object, p.gap_object_support, p.gap_support_object, p.raft_base_top_z, p.raft_interface_top_z, p.raft_contact_top_z, p.object_print_z_min, p.object_print_z_max, p.object_print_z_uncompensated_max, p.object_shrinkage_compensation_z});
        int nozzle = r["nozzle"].get<int>();
        put("n", {Slicing::min_layer_height_from_nozzle(full, nozzle), Slicing::max_layer_height_from_nozzle(full, nozzle)});
        std::vector<double> profile = layer_height_profile_from_ranges(p, o.layer_config_ranges);
        put("ranges", profile);
        if (!r["quality"].is_null()) {
            profile = layer_height_profile_adaptive(p, o, r["quality"].get<float>());
            put("adaptive", profile);
        }
        if (!r["smooth"].is_null()) {
            profile = smooth_height_profile(profile, p, HeightProfileSmoothingParams(r["smooth"][0].get<unsigned>(), r["smooth"][1].get<bool>()));
            put("smooth", profile);
        }
        for (auto &e : r["edits"]) {
            double z = e[0].get<double>(), band = e[2].get<double>();
            // The reference reads in front of the profile.
            if (!p.first_object_layer_height_fixed() && z - 0.5 * band <= 0) continue;
            adjust_layer_height_profile(o, p, profile, z, e[1].get<double>(), band, LayerHeightEditActionType(e[3].get<int>()));
            put("edit", profile);
        }
        std::vector<double> layers = generate_object_layers(p, profile, r["precise"].get<bool>());
        put("layers", layers);
        printf(" %d", check_object_layers_fixed(p, profile));
        int rows = r["texture"][0].get<int>(), cols = r["texture"][1].get<int>();
        // The reference writes past the end of the half-size texture when the full one is well filled.
        std::vector<unsigned char> data(rows * cols * 9);
        printf(" %d ", generate_layer_height_texture(p, layers, data.data(), rows, cols, r["texture"][2].get<bool>()));
        data.resize(rows * cols * 5);
        uint32_t hash = 2166136261;
        for (unsigned char b : data) hash = (hash ^ b) * 16777619;
        printf("%x\n", hash);
    }
}
