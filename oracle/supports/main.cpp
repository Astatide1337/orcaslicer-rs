#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include <any>
#include <cinttypes>
#include <fstream>
#include <iostream>
#include <map>
#include <sstream>
#include <variant>
#include <boost/log/core.hpp>
#include <nlohmann/json.hpp>
#include <tbb/tbb.h>
#include "Model.hpp"
#define private public
#define protected public
#include "Print.hpp"
#include "Support/SupportMaterial.hpp"
#undef private
#undef protected
#include "Layer.hpp"
using namespace Slic3r;
using json = nlohmann::json;

// ModelVolume::mmuseg_ts is never initialized. Memory that is zero makes the reference read the paint.
void *operator new(size_t size) {
    if (void *p = calloc(1, size ? size : 1))
        return p;
    throw std::bad_alloc();
}
void operator delete(void *p) noexcept { free(p); }
void operator delete(void *p, size_t) noexcept { free(p); }
#include "Support/SupportCommon.hpp"
#include <cstring>
#include <chrono>

static uint64_t bits(double d) {
    uint64_t u;
    std::memcpy(&u, &d, sizeof u);
    return u;
}
static json paths(const Polygons &ps) {
    json out = json::array();
    for (auto &p : ps) {
        json path = json::array();
        for (auto &v : p.points) path.push_back({v.x(), v.y()});
        out.push_back(path);
    }
    return out;
}
static json layers(const SupportGeneratorLayersPtr &ls) {
    json out = json::array();
    for (auto l : ls)
        out.push_back({bits(l->print_z), bits(l->bottom_z), bits(l->height), l->bridging, paths(l->polygons)});
    return out;
}
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    tbb::global_control threads(tbb::global_control::max_allowed_parallelism, 1);
    using Clock = std::chrono::steady_clock;
    Clock::duration elapsed{};
    for (std::string line; std::getline(std::cin, line);) {
        auto r = json::parse(line);
        Model model;
        auto &obj = *model.add_object();
        double h = r["h"];
        obj.add_volume(make_cube(5, 8, h), ModelVolumeType::MODEL_PART, false);
        auto roof = make_cube(r["w"], 8, 1.);
        roof.translate(0., 0., h);
        auto v = obj.add_volume(std::move(roof), ModelVolumeType::MODEL_PART, false);
        if (r["multi"].get<bool>()) v->config.set("extruder", 2);
        if (r["ledge"].get<bool>()) obj.add_volume(make_cube(9, 8, 0.4), ModelVolumeType::MODEL_PART, false);
        obj.add_instance()->set_offset(Vec3d(100., 100., 0.));
        Print print;
        print.set_status_silent();
        auto c = DynamicPrintConfig::full_print_config();
        for (auto &[k, val] : r["config"].items()) c.set_deserialize_strict(k, val.get<std::string>());
        print.apply(model, c);
        auto o = print.m_objects.at(0);
        o->slice();
        for (auto l : o->m_layers) l->restore_untyped_slices();
        for (auto l : o->m_layers) l->anchor_bridges_in_neighbours();
        for (auto l : o->m_layers) l->make_perimeters();
        o->detect_surfaces_type();
        auto &p = o->slicing_parameters();
        PrintObjectSupportMaterial gen(o, p);
        SupportGeneratorLayerStorage storage;
        auto start = Clock::now();
        auto covered = gen.buildplate_covered(*o);
        elapsed += Clock::now() - start;
        json input, output;
        auto width = o->config().line_width.get_abs_value(nozzle_diameter_for_filament(
            print.config(), o->config().support_interface_filament, print.is_BBL_printer()));
        input["width"] = bits(scale_(width));
        input["raft"] = p.raft_layers();
        input["settings"] = {bits(p.first_print_layer_height), bits(p.raft_interface_top_z),
            bits(p.object_print_z_min), bits(p.max_suport_layer_height), p.zero_gap_interface_top,
            gen.synchronize_layers(), bits(gen.m_support_params.support_layer_height_min), gen.build_plate_only()};
        for (auto l : o->m_layers) {
            json slices = json::array();
            for (auto &ex : l->lslices) slices.push_back(paths(to_polygons(ex)));
            input["object"].push_back({bits(l->print_z), bits(l->height), slices});
        }
        output["covered"] = json::array();
        for (auto &ps : covered) output["covered"].push_back(paths(ps));
        auto top = gen.top_contact_layers(*o, covered, storage);
        for (auto l : o->m_layers) output["sharp"].push_back(paths(to_polygons(l->sharp_tails)));
        std::vector<Polygons> areas;
        SupportGeneratorLayersPtr bottom;
        if (!top.empty()) bottom = gen.bottom_contact_layers_and_layer_support_areas(*o, top, covered, storage, areas);
        for (auto &ps : areas) input["areas"].push_back(paths(ps));
        input["gaps"] = {bits(p.gap_support_object), bits(p.gap_object_support), bits(p.raft_contact_top_z), bits(gen.m_support_params.gap_xy)};
        input["top"] = layers(top);
        input["bottom"] = layers(bottom);
        start = Clock::now();
        auto mid = gen.raft_and_intermediate_support_layers(*o, bottom, top, storage);
        gen.generate_base_layers(*o, bottom, top, mid, areas);
        gen.trim_top_contacts_by_bottom_contacts(*o, bottom, top);
        elapsed += Clock::now() - start;
        output["top"] = layers(top);
        output["mid"] = layers(mid);
        const auto &params = gen.m_support_params;
        input["raft_params"] = {p.base_raft_layers, p.interface_raft_layers, bits(p.base_raft_layer_height),
            bits(p.interface_raft_layer_height), bits(params.gap_xy_first_layer),
            bits(o->config().raft_first_layer_expansion), params.first_layer_flow.scaled_width()};
        input["interface_params"] = {params.num_top_interface_layers, params.num_bottom_interface_layers,
            params.num_top_base_interface_layers, params.num_bottom_base_interface_layers};
        SupportGeneratorLayersPtr empty;
        bool grid = params.support_style == smsGrid;
        start = Clock::now();
        auto [interfaces, base_interfaces] = generate_interface_layers(o->config(), params, bottom, top, empty, empty, mid, storage);
        if (grid) elapsed += Clock::now() - start;
        if (!grid) {
            input["snug"] = {layers(mid), layers(interfaces), layers(base_interfaces)};
            input["kinds"] = json::array();
            for (auto l : interfaces) input["kinds"].push_back(l->layer_type == SupporLayerType::TopInterface);
        }
        start = Clock::now();
        auto raft = generate_raft_base(*o, params, p, top, interfaces, base_interfaces, mid, storage);
        elapsed += Clock::now() - start;
        output["raft"] = layers(raft);
        output["columns"] = json::array();
        for (auto l : raft) output["columns"].push_back(l->contact_polygons ? paths(*l->contact_polygons) : json(nullptr));
        output["interfaces"] = layers(interfaces);
        output["base_interfaces"] = layers(base_interfaces);
        output["base"] = layers(mid);
        output["contacts"] = layers(top);
        start = Clock::now();
        generate_support_layers(*o, raft, bottom, top, mid, interfaces, base_interfaces);
        elapsed += Clock::now() - start;
        output["installed"] = json::array();
        for (auto l : o->support_layers())
            output["installed"].push_back({bits(l->print_z), bits(l->height), l->interface_id()});
        std::cout << input.dump() << '\n' << output.dump() << '\n';
    }
    std::cerr << "C++ layer operations " << std::chrono::duration<double>(elapsed).count() << " s\n";
}
