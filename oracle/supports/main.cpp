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
#include "Support/TreeModelVolumes.hpp"
#define private public
#include "Support/TreeSupport.hpp"
#undef private
#include "BuildVolume.hpp"
#include <cstring>
#include <chrono>
#include "ExtrusionEntityCollection.hpp"
// Detection helpers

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
static json path(const ExtrusionPath &p) {
    json points = json::array();
    for (auto &pt : p.polyline.points) points.push_back({pt.x(),pt.y(),pt.z()});
    return {int(p.role()), p.can_reverse(), bits(p.mm3_per_mm), bits(p.width), bits(p.height), points};
}
static json entities(const ExtrusionEntityCollection &c) {
    json children = json::array();
    for (auto e : c.entities) {
        if (auto child = dynamic_cast<ExtrusionEntityCollection *>(e)) children.push_back(entities(*child));
        else if (auto multi = dynamic_cast<ExtrusionMultiPath *>(e)) {
            json parts = json::array();
            for (auto &p : multi->paths) parts.push_back(path(p));
            children.push_back({"multi", multi->can_reverse(), parts});
        } else if (auto loop = dynamic_cast<ExtrusionLoop *>(e)) {
            json parts = json::array();
            for (auto &p : loop->paths) parts.push_back(path(p));
            children.push_back({"loop", int(loop->loop_role()), parts});
        } else children.push_back(path(dynamic_cast<const ExtrusionPath &>(*e)));
    }
    return {c.no_sort, c.can_reverse(), children};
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
        if (r.contains("paint")) v->supported_facets.set_triangle_from_string(r.value("face", 0), r["paint"].get<std::string>());
        if (r.contains("bridge")) { auto pier = make_cube(2,8,h); pier.translate(r["w"].get<double>() - 2.,0.,0.); obj.add_volume(std::move(pier), ModelVolumeType::MODEL_PART, false); }
        if (r["ledge"].get<bool>()) obj.add_volume(make_cube(9, 8, 0.4), ModelVolumeType::MODEL_PART, false);
        if (r.contains("hole")) {
            auto hole = make_cube(1.5, 2., h + 2.);
            hole.translate(6., 3., 0.);
            obj.add_volume(std::move(hole), ModelVolumeType::NEGATIVE_VOLUME, false);
        }
        if (r.contains("modifier")) {
            auto mesh = make_cube(2., 4., h + 1.);
            mesh.translate(6., 2., 0.);
            obj.add_volume(std::move(mesh), r["modifier"] == "block" ? ModelVolumeType::SUPPORT_BLOCKER : ModelVolumeType::SUPPORT_ENFORCER, false);
        }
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
        if (r.contains("belt")) {
            o->m_slicing_params.belt_floor_shear_factor = r.at("belt");
            o->m_slicing_params.belt_floor_from_axis = r.at("axis");
            o->m_slicing_params.belt_floor_z_shift = r.at("shift");
        }
        auto &p = o->slicing_parameters();
        if (r.contains("tree_generation")) {
            auto start = Clock::now();
            if (r.at("tree_generation") == "contacts" || r.at("tree_generation") == "columns") {
                TreeSupport tree(*o, p);
                tree.detect_overhangs();
                tree.create_tree_support_layers();
                tree.m_ts_data = o->alloc_tree_support_preview_cache();
                tree.generate_contact_points();
                auto heights = tree.plan_layer_heights();
                if (r.at("tree_generation") == "columns") {
                    tree.m_ts_data->layer_heights = heights;
                    tree.drop_nodes();
                    tree.smooth_nodes();
                }
                elapsed += Clock::now() - start;
                json levels = json::array();
                for (auto h : heights)
                    levels.push_back({bits(h.print_z), bits(h.height), h.obj_layer_nr});
                json nodes = json::array();
                for (size_t i = 0; i < tree.contact_nodes.size(); ++i)
                    for (auto n : tree.contact_nodes[i])
                        nodes.push_back({i, n->position.x(), n->position.y(),
                            bits(n->print_z), bits(n->height), bits(n->radius), n->distance_to_top,
                            n->support_roof_layers_below, n->is_corner, n->is_sharp_tail, n->type == ePolygon,
                            bits(n->dist_mm_to_top), paths(to_polygons(n->overhang))});
                std::cout << r.dump() << '\n' << json::array({levels,nodes}).dump() << '\n';
                continue;
            }
            if (r.at("tree_generation") == "overhangs") TreeSupport(*o, p).detect_overhangs();
            else o->_generate_support_material();
            elapsed += Clock::now() - start;
            json result = json::array();
            for (auto l : o->m_layers)
                if (!l->loverhangs.empty())
                    result.push_back({l->id(), paths(to_polygons(l->loverhangs))});
            if (r.at("tree_generation") == "full") {
                json layers = json::array();
                for (auto l : o->support_layers())
                    layers.push_back({bits(l->print_z), bits(l->height), l->interface_id(),
                        paths(to_polygons(l->support_islands)), entities(l->support_fills)});
                result = layers;
            }
            std::cout << r.dump() << '\n' << result.dump() << '\n';
            continue;
        }
        PrintObjectSupportMaterial gen(o, p);
        SupportGeneratorLayerStorage storage;
        auto covered = gen.buildplate_covered(*o);
        json input, output;
        input["request"] = r;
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
        SupportGeneratorLayerStorage raw_storage;
        SupportGeneratorLayersPtr candidates;
        input["contact_height"] = bits(p.contact_raft_layer_height);
        SupportAnnotations annotations(*o, covered);
        const auto &cfg = o->config();
        if (r.contains("tree")) {
            using namespace TreeSupport3D;
            TreeSupportMeshGroupSettings mesh(*o);
            TreeSupportSettings tree(mesh, p);
            BuildVolume bed;
            TreeModelVolumes volumes(*o, bed, tree.maximum_move_distance, tree.maximum_move_distance_slow, 0);
            coord_t radius = r["tree"];
            double external = 0.;
            for (size_t i = 0; i < o->num_printing_regions(); ++i)
                external = std::max<double>(external, o->printing_region(i).flow(*o, frExternalPerimeter, cfg.layer_height).width());
            input["tree"] = {radius, bits(external), bits(p.first_object_layer_height),json::array()};
            for (auto &layer : o->slice_support_blockers()) input["tree"][3].push_back(paths(layer));
            output["tree"] = json::array();
            using A = TreeModelVolumes::AvoidanceType;
            for (int i = 0; i < int(o->layer_count() + tree.raft_layers.size()); ++i) {
                json layer = {bits(layer_z(p, tree, i)), tree.getRadius(i), tree.recommendedMinRadius(i),
                    paths(volumes.getCollision(0,i,true)), paths(volumes.getCollision(0,i,false)),
                    paths(volumes.getCollision(radius,i,true)), paths(volumes.getCollision(radius,i,false))};
                if (i) {
                    for (auto a : {A::Slow,A::FastSafe,A::Fast})
                        layer.push_back(paths(volumes.getAvoidance(radius,i,a,false,true)));
                    layer.push_back(paths(volumes.getWallRestriction(radius,i,false)));
                    layer.push_back(paths(volumes.getWallRestriction(radius,i,true)));
                    if (tree.support_rests_on_model) {
                        layer.push_back(paths(volumes.getPlaceableAreas(radius,i,[]{})));
                        layer.push_back(paths(volumes.getAvoidance(radius,i,A::Fast,true,true)));
                    }
                }
                output["tree"].push_back(layer);
            }
        }
        input["detection"] = {cfg.support_threshold_angle.value, cfg.enforce_support_layers.value,
            bits(scale_(cfg.support_expansion.value)), bits(scaled<float>(cfg.raft_expansion.value)),
            cfg.support_type.value == stNormalAuto};
        for (size_t i = p.has_raft() ? 0 : 1; i < o->m_layers.size(); ++i) {
            auto &l = *o->m_layers[i];
            Polygons lower = i ? to_polygons(l.lower_layer->lslices) : Polygons{};
            json regions = json::array();
            for (auto region : l.regions()) {
                float fw = region->flow(frExternalPerimeter).scaled_width();
                json raw = json::array();
                for (auto &ex : region->raw_slices) raw.push_back(paths(to_polygons(ex)));
                regions.push_back({paths(to_polygons(region->slices.surfaces)), bits(fw),
                    bits(scale_(cfg.support_threshold_overlap.get_abs_value(unscale_(fw)))), raw});
                if (cfg.bridge_no_support && i) {
                    json lines = json::array();
                    for (auto &line : region->perimeters.as_polylines()) {
                        json pts = json::array();
                        for (auto &pt : line.points) pts.push_back({pt.x(),pt.y()});
                        lines.push_back(pts);
                    }
                    auto f = region->bridging_flow(frPerimeter, cfg.thick_bridges);
                    regions.back().push_back({lines, bits(scale_(print.config().nozzle_diameter.get_at(region->region().config().outer_wall_filament_id - 1))),
                        bits(std::max(f.scaled_width(), f.scaled_spacing()))});
                }
            }
            input["regions"].push_back({regions,
                annotations.blockers_layers.empty() ? json::array() : paths(annotations.blockers_layers[i]),
                annotations.enforcers_layers.empty() ? json::array() : paths(annotations.enforcers_layers[i])});
            SlicesMarginCache margin;
            auto overhang = to_polygons(detect_overhangs(l, i, lower, print.config(), cfg, annotations, gen.m_support_params.gap_xy));
            auto raw = paths(overhang);
            auto [contact, enforced, width] = detect_contacts(l, i, overhang, lower, print.config(), cfg, annotations, margin, gen.m_support_params.gap_xy);
            output["detection"].push_back({raw, paths(contact), paths(enforced), bits(width)});
            if (!contact.empty()) {
                double bridge = 0.;
                if (cfg.thick_bridges && SupportMaterialInternal::has_bridging_extrusions(l)) {
                    for (auto r : l.regions()) bridge += r->region().bridging_height_avg(print.config());
                    bridge /= l.regions().size();
                }
                input["regions"].back().push_back(bits(bridge));
                auto [regular, thick] = new_contact_layer(print.config(), cfg, p, gen.m_support_params.support_layer_height_min, l, raw_storage);
                for (auto candidate : {regular, thick}) if (candidate) {
                    candidate->polygons = contact;
                    candidates.push_back(candidate);
                }
            }
            l.sharp_tails.clear();
            l.sharp_tails_height.clear();
            l.cantilevers.clear();
        }
        merge_contact_layers(p, gen.m_support_params.support_layer_height_min, candidates);
        output["candidates"] = layers(candidates);
        auto top = gen.top_contact_layers(*o, covered, storage);
        for (auto l : o->m_layers) output["sharp"].push_back(paths(to_polygons(l->sharp_tails)));
        {
            output["projected_top"] = layers(top);
            for (auto l : o->m_layers) {
                Polygons surfaces;
                for (auto region : l->regions())
                    for (auto &surface : region->slices.surfaces)
                        if (surface.surface_type == stTop) polygons_append(surfaces, surface.expolygon);
                input["surfaces"].push_back(paths(surfaces));
            }
        }
        std::vector<Polygons> areas;
        SupportGeneratorLayersPtr bottom;
        if (!top.empty()) bottom = gen.bottom_contact_layers_and_layer_support_areas(*o, top, covered, storage, areas);
        output["areas"] = json::array();
        for (auto &ps : areas) output["areas"].push_back(paths(ps));
        input["gaps"] = {bits(p.gap_support_object), bits(p.gap_object_support), bits(p.raft_contact_top_z), bits(gen.m_support_params.gap_xy)};
        output["bottom"] = layers(bottom);
        auto mid = gen.raft_and_intermediate_support_layers(*o, bottom, top, storage);
        gen.generate_base_layers(*o, bottom, top, mid, areas);
        gen.trim_top_contacts_by_bottom_contacts(*o, bottom, top);
        output["top"] = layers(top);
        output["mid"] = layers(mid);
        const auto &params = gen.m_support_params;
        input["raft_params"] = {p.base_raft_layers, p.interface_raft_layers, bits(p.base_raft_layer_height),
            bits(p.interface_raft_layer_height), bits(params.gap_xy_first_layer),
            bits(o->config().raft_first_layer_expansion), params.first_layer_flow.scaled_width()};
        input["config"] = r["config"];
        input["extra"] = {bits(p.layer_height), p.zero_gap_interface_bottom, print.is_BBL_printer(), o->object_extruders()};
        for (size_t i = 0; i < o->num_printing_regions(); ++i)
            input["ratios"].push_back(bits(o->printing_region(i).config().bridge_flow));
        auto flow = [](const Flow &f) { return json{bits(f.width()), bits(f.height()), bits(f.spacing()), bits(f.nozzle_diameter()), f.bridge()}; };
        output["parameters"] = {
            flow(params.first_layer_flow), flow(params.support_material_flow), flow(params.support_material_interface_flow),
            flow(params.support_material_bottom_interface_flow), flow(params.raft_interface_flow), flow(params.ironing_flow),
            bits(params.support_extrusion_width), params.can_merge_support_regions, bits(params.support_layer_height_min),
            bits(params.gap_xy), bits(params.gap_xy_first_layer), bits(params.base_angle), bits(params.interface_angle),
            bits(params.top_interface_spacing), bits(params.bottom_interface_spacing), bits(params.top_interface_density),
            bits(params.bottom_interface_density), bits(params.raft_interface_density), bits(params.support_spacing),
            bits(params.support_density), int(params.support_style), int(params.base_fill_pattern),
            int(params.interface_fill_pattern), int(params.raft_interface_fill_pattern), int(params.contact_fill_pattern),
            params.with_sheath, bits(params.tree_branch_diameter_double_wall_area_scaled),
            bits(params.raft_angle_1st_layer), bits(params.raft_angle_base), bits(params.raft_angle_interface),
            bits(params.raft_interface_angle(0)), bits(params.raft_interface_angle(1)),
            bits(params.support_interface_angle(0)), bits(params.support_interface_angle(1)),
            params.independent_layer_height, params.ironing, int(params.ironing_pattern), bits(params.ironing_spacing)};
        output["interface_params"] = {params.num_top_interface_layers, params.num_bottom_interface_layers,
            params.num_top_base_interface_layers, params.num_bottom_base_interface_layers};
        SupportGeneratorLayersPtr empty;
        output["overhangs"] = json::array();
        for (auto l : top) output["overhangs"].push_back(l->overhang_polygons ? paths(*l->overhang_polygons) : json(nullptr));
        auto [interfaces, base_interfaces] = generate_interface_layers(o->config(), params, bottom, top, empty, empty, mid, storage);
        auto raft = generate_raft_base(*o, params, p, top, interfaces, base_interfaces, mid, storage);
        output["raft"] = layers(raft);
        output["columns"] = json::array();
        for (auto l : raft) output["columns"].push_back(l->contact_polygons ? paths(*l->contact_polygons) : json(nullptr));
        output["interfaces"] = layers(interfaces);
        output["base_interfaces"] = layers(base_interfaces);
        output["base"] = layers(mid);
        output["contacts"] = layers(top);
        generate_support_layers(*o, raft, bottom, top, mid, interfaces, base_interfaces);
        output["installed"] = json::array();
        for (auto l : o->support_layers())
            output["installed"].push_back({bits(l->print_z), bits(l->height), l->interface_id()});
        generate_support_toolpaths(o->support_layers(), cfg, params, p, raft, bottom, top, mid, interfaces, base_interfaces);
        output["toolpaths"] = json::array();
        for (auto l : o->support_layers())
            output["toolpaths"].push_back({paths(to_polygons(l->support_islands)), entities(l->support_fills)});
        // Check the public entry point independently from the intermediate operations.
        o->clear_support_layers();
        for (auto l : o->m_layers) {
            l->sharp_tails.clear();
            l->sharp_tails_height.clear();
            l->cantilevers.clear();
        }
        auto start = Clock::now();
        gen.generate(*o);
        elapsed += Clock::now() - start;
        output["generated"] = json::array();
        for (auto l : o->support_layers())
            output["generated"].push_back({paths(to_polygons(l->support_islands)), entities(l->support_fills)});
        std::cout << input.dump() << '\n' << output.dump() << '\n';
    }
    std::cerr << "C++ supports " << std::chrono::duration<double>(elapsed).count() << " s\n";
}
