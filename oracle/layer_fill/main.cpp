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
#undef private
#undef protected
#include "Layer.hpp"
using namespace Slic3r;
using json = nlohmann::json;
static void deserialize(DynamicPrintConfig &c, const json &values) {
    for (auto &[k, v] : values.items())
        c.set_deserialize_strict(k, v.get<std::string>());
}
static Transform3d matrix(const json &r) {
    Transform3d m = Transform3d::Identity();
    for (int i = 0; i < 12; ++i)
        m(i / 4, i % 4) = r[i].get<double>();
    return m;
}
static void paint(FacetsAnnotation &facets, const json &r) {
    for (auto &[face, text] : r.items())
        facets.set_triangle_from_string(std::stoi(face), text.get<std::string>());
}
static Model read_model(const json &r) {
    Model model;
    for (auto &object : r) {
        ModelObject &o = *model.add_object();
        for (auto &[k, v] : object["config"].items()) {
            ConfigSubstitutionContext context(ForwardCompatibilitySubstitutionRule::Disable);
            o.config.set_deserialize(k, v.get<std::string>(), context);
        }
        for (auto &volume : object["volumes"]) {
            indexed_triangle_set its;
            for (auto &v : volume["vertices"])
                its.vertices.emplace_back(v[0].get<float>(), v[1].get<float>(), v[2].get<float>());
            for (auto &f : volume["faces"])
                its.indices.emplace_back(f[0].get<int>(), f[1].get<int>(), f[2].get<int>());
            ModelVolume &v =
                *o.add_volume(TriangleMesh(std::move(its)), ModelVolumeType(volume["type"].get<int>()));
            v.set_transformation(matrix(volume["matrix"]));
            for (auto &[k, value] : volume["config"].items()) {
                ConfigSubstitutionContext context(ForwardCompatibilitySubstitutionRule::Disable);
                v.config.set_deserialize(k, value.get<std::string>(), context);
            }
            paint(v.mmu_segmentation_facets, volume["colors"]);
            paint(v.fuzzy_skin_facets, volume["fuzzy"]);
        }
        for (auto &i : object["instances"])
            o.add_instance()->set_transformation(Geometry::Transformation(matrix(i)));
        for (auto &x : object["ranges"])
            deserialize(const_cast<DynamicPrintConfig &>(
                            o.layer_config_ranges[{x[0].get<double>(), x[1].get<double>()}].get()),
                        x[2]);
    }
    for (auto &x : r.empty() ? json::array() : r[0]["tool_changes"])
        model.plates_custom_gcodes[0].gcodes.push_back(
            {x[0].get<double>(), CustomGCode::ToolChange, x[1].get<int>(), "", ""});
    return model;
}
static json points(const MultiPoint &p) {
    json result = json::array();
    for (auto &q : p.points)
        result.push_back({q.x(), q.y()});
    return result;
}
static json polygon(const ExPolygon &p) {
    json result = json::array({points(p.contour)});
    for (auto &h : p.holes)
        result.push_back(points(h));
    return result;
}
static uint64_t bits(double v) {
    uint64_t b;
    memcpy(&b, &v, 8);
    return b;
}
#include "Fill/Fill.cpp"
#include "Fill/Lightning/Generator.hpp"
static std::ostringstream stream;
template <class T> static std::string hex_bits(T v) {
    uint64_t n = 0;
    memcpy(&n, &v, sizeof v);
    std::ostringstream ss;
    ss << std::hex << n;
    return ss.str();
}
static void emit_path(const ExtrusionPath &p) {
    if (!p.polyline.fitting_result.empty() || p.z_contoured)
        throw std::runtime_error("unexpected nonlinear fill");
    stream << ' ' << p.can_reverse() << p.is_force_no_extrusion() << p.z_contoured << ' ' << p.inset_idx << ' '
           << hex_bits(p.overhang_degree) << ' ' << p.curve_degree << ' ' << int(p.role()) << ' '
           << hex_bits(p.width) << ' ' << hex_bits(p.height) << ' ' << hex_bits(p.mm3_per_mm) << ' '
           << p.polyline.size();
    for (auto &q : p.polyline.points)
        stream << ' ' << q.x() << ' ' << q.y() << ' ' << q.z();
}
static void emit(const ExtrusionEntityCollection &c) {
    stream << " C " << c.size() << ' ' << c.inset_idx << ' ' << c.no_sort << c.can_reverse();
    for (auto *e : c.entities) {
        if (auto *l = dynamic_cast<ExtrusionLoop *>(e)) {
            stream << " L " << l->inset_idx << ' ' << int(l->loop_role()) << ' ' << l->print_after_infill << ' '
                   << l->paths.size();
            for (auto &p : l->paths)
                emit_path(p);
        } else if (auto *child = dynamic_cast<ExtrusionEntityCollection *>(e))
            emit(*child);
        else if (auto *m = dynamic_cast<ExtrusionMultiPath *>(e)) {
            stream << " M " << m->inset_idx << " " << m->can_reverse() << " " << m->paths.size();
            for (auto &p : m->paths)
                emit_path(p);
        } else {
            stream << " P";
            emit_path(*dynamic_cast<ExtrusionPath *>(e));
        }
    }
}

static std::string entities(Layer *l) {
    stream.str("");
    for (auto reg : l->regions())
        emit(reg->fills);
    return stream.str();
}
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    tbb::global_control threads(tbb::global_control::max_allowed_parallelism, 1);
    for (std::string line; std::getline(std::cin, line);) {
        json r = json::parse(line);
        SCALING_FACTOR = r.value("large", false) ? SCALING_FACTOR_INTERNAL_LARGE_PRINTER : SCALING_FACTOR_INTERNAL;
        Print print;
        print.set_status_silent();
        print.is_BBL_printer() = false;
        auto c = DynamicPrintConfig::full_print_config();
        deserialize(c, r["config"]);
        auto model = read_model(r["objects"]);
        print.apply(model, c);
        auto o = print.m_objects.at(0);
        o->slice();
        o->make_perimeters();
        o->prepare_infill();
        std::vector<std::pair<const Surface *, const Layer *>> bridges;
        for (auto l : o->layers())
            for (auto reg : l->regions())
                for (auto &s : reg->fill_surfaces.surfaces)
                    if (s.surface_type == stInternalBridge)
                        bridges.emplace_back(&s, l);
        auto trees = o->prepare_adaptive_infill_data(bridges);
        auto lightning = o->prepare_lightning_infill_data();
        o->m_adaptive_infill_fields = o->prepare_adaptive_infill_fields();
        json expected = json::array();
        for (auto &box : o->separated_body_bboxes())
            r["boxes"].push_back({box.min.x(), box.min.y(), box.max.x(), box.max.y()});
        for (auto l : o->layers()) {
            json state;
            state["ids"] = l->lslices_separated_component_ids;
            for (auto &p : l->lslices)
                state["slices"].push_back(polygon(p));
            for (auto reg : l->regions()) {
                json region;
                for (auto &s : reg->slices.surfaces)
                    region["typed"].push_back({s.surface_type, polygon(s.expolygon)});
                for (auto &s : reg->fill_surfaces.surfaces)
                    region["surfaces"].push_back({s.surface_type, bits(s.thickness), s.thickness_layers,
                                                  bits(s.bridge_angle), s.extra_perimeters, polygon(s.expolygon)});
                for (auto &p : reg->fill_no_overlap_expolygons)
                    region["areas"].push_back(polygon(p));
                state["regions"].push_back(region);
            }
            r["layers"].push_back(state);
            // Keep independent layer operations reproducible even when the caller runs layers in parallel.
            srand(1);
            json lines = json::array();
            for (auto &p : l->generate_sparse_infill_polylines_for_anchoring(&trees, lightning.get()))
                lines.push_back(points(p));
            srand(1);
            LockRegionParam lock;
            json groups = json::array();
            for (auto &g : group_fills(*l, lock)) {
                json polys = json::array();
                for (auto &e : g.expolygons)
                    polys.push_back(polygon(e));
                auto &a = g.params;
                json no_overlap = json::array();
                for (auto &e : g.no_overlap_expolygons)
                    no_overlap.push_back(polygon(e));
                auto &s = g.surface;
                groups.push_back({g.region_id,
                                  a.pattern,
                                  bits(a.spacing),
                                  bits(a.angle),
                                  a.extrusion_role,
                                  polys,
                                  g.region_id_group,
                                  no_overlap,
                                  {s.surface_type, bits(s.thickness), s.thickness_layers, bits(s.bridge_angle),
                                   s.extra_perimeters},
                                  {a.extruder,
                                   a.bridge,
                                   a.fixed_angle,
                                   bits(a.density),
                                   a.multiline,
                                   bits(a.anchor_length),
                                   bits(a.anchor_length_max),
                                   bits(a.flow.width()),
                                   bits(a.flow.height()),
                                   bits(a.flow.nozzle_diameter()),
                                   bits(a.flow.spacing()),
                                   a.flow.bridge(),
                                   bits(a.role_speed),
                                   bits(a.role_flow_ratio),
                                   bits(a.lateral_lattice_angle_1),
                                   bits(a.lateral_lattice_angle_2),
                                   a.symmetric_infill_y_axis,
                                   a.infill_complete_top,
                                   bits(a.infill_lock_depth),
                                   bits(a.skin_infill_depth),
                                   bits(a.infill_overhang_angle),
                                   a.gyroid_optimized,
                                   a.adaptive_infill_mode,
                                   bits(a.adaptive_infill_interior_density),
                                   a.adaptive_infill_gradient,
                                   bits(a.smooth_factor),
                                   a.center_of_surface_pattern,
                                   a.separated_infills,
                                   a.fill_order}});
            }
            srand(1);
            l->make_fills(&trees, lightning.get());
            auto fills = entities(l);
            for (auto reg : l->regions())
                reg->fills.clear();
            srand(1);
            l->make_ironing();
            srand(1);
            expected.push_back({bits(calculate_infill_rotation_angle(o, l->id(), 45., r["rotation"])), lines,
                                groups, fills, entities(l)});
        }
        std::cout << r.dump() << "\t" << expected.dump() << std::endl;
    }
}
