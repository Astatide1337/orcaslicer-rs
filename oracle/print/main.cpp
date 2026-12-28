// Runs Print::apply and the first steps of each object for every request of cases.py, and prints
// the state that later steps depend on. Fields are separated by tabs. Floating point numbers are
// the hexadecimal digits of their bits, and polygons a hash, or all points when FULL is set.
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
#include "ConnectedBodies.hpp"
#include "ExtrusionEntityCollection.hpp"
#include "Layer.hpp"
#include <random>
// run.sh makes fuzzy skin draw from this generator instead of one that starts at random.
std::mt19937 fuzzy_generator;
using namespace Slic3r;
using json = nlohmann::json;

// ModelVolume::mmuseg_ts is never initialized. Memory that is zero makes the reference read the paint.
void *operator new(size_t size) {
    if (void *p = calloc(1, size ? size : 1)) return p;
    throw std::bad_alloc();
}
void operator delete(void *p) noexcept { free(p); }
void operator delete(void *p, size_t) noexcept { free(p); }

static std::string out;
static const bool full = getenv("FULL") != nullptr;
template<class... T> static void put(const char *format, T... v) {
    char buffer[64];
    snprintf(buffer, sizeof buffer, format, v...);
    out += buffer;
}
static void bits(double v) { uint64_t b; memcpy(&b, &v, 8); put(" %" PRIx64, b); }
static void bits(float v) { uint32_t b; memcpy(&b, &v, 4); put(" %" PRIx32, b); }
static void name(const std::string &s) { out += "\t" + s; }
static uint64_t hash;
static void add(int64_t v) {
    if (full) put(" %" PRId64, v);
    hash = (hash ^ uint64_t(v)) * 1099511628211ull;
}
static void add(const Polygon &p) { add(p.size()); for (auto &q : p.points) { add(q.x()); add(q.y()); } }
static void shapes(const ExPolygons &e) {
    put(" %zu", e.size());
    if (e.empty()) return;
    hash = 14695981039346656037ull;
    for (auto &x : e) { add(x.contour); add(x.holes.size()); for (auto &h : x.holes) add(h); }
    put(":%" PRIx64, hash);
}
static void config(const char *title, const ConfigBase &c) {
    name(title);
    auto keys = c.keys();
    std::sort(keys.begin(), keys.end());
    for (auto &k : keys) {
        auto *def = print_config_def.get(k);
        std::string v = c.opt_serialize(k);
        if (def && std::unique_ptr<ConfigOption>(def->create_default_option())->serialize() == v) continue;
        out += " " + k + "=" + json(v).dump(-1, ' ', false, json::error_handler_t::replace);
    }
}
static void numbers(const char *title, const std::vector<unsigned> &v) { name(title); for (auto x : v) put(" %u", x); }
static void deserialize(DynamicPrintConfig &c, const json &values) {
    for (auto &[k, v] : values.items()) c.set_deserialize_strict(k, v.get<std::string>());
}
static Transform3d matrix(const json &r) {
    Transform3d m = Transform3d::Identity();
    for (int i = 0; i < 12; ++i) m(i / 4, i % 4) = r[i].get<double>();
    return m;
}
static void paint(FacetsAnnotation &facets, const json &r) {
    for (auto &[face, text] : r.items()) facets.set_triangle_from_string(std::stoi(face), text.get<std::string>());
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
            for (auto &v : volume["vertices"]) its.vertices.emplace_back(v[0].get<float>(), v[1].get<float>(), v[2].get<float>());
            for (auto &f : volume["faces"]) its.indices.emplace_back(f[0].get<int>(), f[1].get<int>(), f[2].get<int>());
            ModelVolume &v = *o.add_volume(TriangleMesh(std::move(its)), ModelVolumeType(volume["type"].get<int>()));
            v.set_transformation(matrix(volume["matrix"]));
            for (auto &[k, value] : volume["config"].items()) {
                ConfigSubstitutionContext context(ForwardCompatibilitySubstitutionRule::Disable);
                v.config.set_deserialize(k, value.get<std::string>(), context);
            }
            paint(v.mmu_segmentation_facets, volume["colors"]);
            paint(v.fuzzy_skin_facets, volume["fuzzy"]);
        }
        for (auto &i : object["instances"]) o.add_instance()->set_transformation(Geometry::Transformation(matrix(i)));
        for (auto &x : object["ranges"]) deserialize(const_cast<DynamicPrintConfig&>(o.layer_config_ranges[{x[0].get<double>(), x[1].get<double>()}].get()), x[2]);
    }
    for (auto &x : r.empty() ? json::array() : r[0]["tool_changes"])
        model.plates_custom_gcodes[0].gcodes.push_back({x[0].get<double>(), CustomGCode::ToolChange, x[1].get<int>(), "", ""});
    return model;
}
static void surfaces(const Surfaces &all) {
    put(" %zu", all.size());
    if (all.empty()) return;
    hash = 14695981039346656037ull;
    for (auto &s : all) {
        uint64_t b[2];
        memcpy(b, &s.thickness, 8);
        memcpy(b + 1, &s.bridge_angle, 8);
        add(s.surface_type); add(b[0]); add(s.thickness_layers); add(b[1]); add(s.extra_perimeters);
        add(s.expolygon.contour);
        add(s.expolygon.holes.size());
        for (auto &h : s.expolygon.holes) add(h);
    }
    put(":%" PRIx64, hash);
}
static void number(double v) { uint64_t b; memcpy(&b, &v, 8); add(b); }
static void path(const ExtrusionPath &p) {
    add(p.role()); add(p.can_reverse()); add(p.is_force_no_extrusion()); add(p.z_contoured); add(p.inset_idx); add(p.curve_degree);
    number(p.overhang_degree); number(p.mm3_per_mm); number(p.width); number(p.height);
    add(p.polyline.size());
    for (auto &q : p.polyline.points) { add(q.x()); add(q.y()); add(q.z()); }
    for (auto &f : p.polyline.fitting_result) {
        add(f.start_point_index); add(f.end_point_index); add(int(f.path_type));
        if (f.path_type == EMovePathType::Linear_move) continue;
        add(f.arc_data.center.x()); add(f.arc_data.center.y());
        number(f.arc_data.radius); number(f.arc_data.length); number(f.arc_data.angle_radians);
    }
}
static void entities(const ExtrusionEntityCollection &c) {
    add('C'); add(c.entities.size()); add(c.inset_idx); add(c.no_sort); add(c.can_reverse());
    for (auto *e : c.entities) {
        if (auto *l = dynamic_cast<ExtrusionLoop*>(e)) {
            add('L'); add(l->inset_idx); add(l->loop_role()); add(l->print_after_infill); add(l->paths.size());
            for (auto &p : l->paths) path(p);
        } else if (auto *child = dynamic_cast<ExtrusionEntityCollection*>(e)) entities(*child);
        else if (auto *m = dynamic_cast<ExtrusionMultiPath*>(e)) {
            add('M'); add(m->inset_idx); add(m->can_reverse()); add(m->paths.size());
            for (auto &p : m->paths) path(p);
        } else { add('P'); path(*dynamic_cast<ExtrusionPath*>(e)); }
    }
}
static void extrusions(const ExtrusionEntityCollection &c) {
    put(" %zu", c.entities.size());
    if (c.entities.empty()) return;
    hash = 14695981039346656037ull;
    entities(c);
    put(":%" PRIx64, hash);
}
static void fill_surfaces(const char *title, PrintObject *o) {
    name(title);
    for (Layer *l : o->m_layers) for (LayerRegion *r : l->regions()) surfaces(r->fill_surfaces.surfaces);
}
// PrintObject::make_perimeters and prepare_infill, with the state after each step.
static void steps(PrintObject *o) {
    auto each = [o](const char *title, auto f) {
        name(title);
        for (Layer *l : o->m_layers) for (LayerRegion *r : l->regions()) f(r);
    };
    for (Layer *l : o->m_layers) l->restore_untyped_slices();
    for (Layer *l : o->m_layers) l->anchor_bridges_in_neighbours();
    each("anchored", [](LayerRegion *r) { shapes(to_expolygons(r->slices.surfaces)); });
    for (size_t i = 0; i < o->m_layers.size(); ++i) {
        fuzzy_generator.seed(1000 + i);
        o->m_layers[i]->make_perimeters();
    }
    each("walls", [](LayerRegion *r) { extrusions(r->perimeters); });
    each("gaps", [](LayerRegion *r) { extrusions(r->thin_fills); });
    fill_surfaces("inside", o);
    each("fill", [](LayerRegion *r) { shapes(r->fill_expolygons); });
    each("no_overlap", [](LayerRegion *r) { shapes(r->fill_no_overlap_expolygons); });
    o->detect_surfaces_type();
    each("typed", [](LayerRegion *r) { surfaces(r->slices.surfaces); });
    fill_surfaces("detected", o);
    for (Layer *l : o->m_layers) for (LayerRegion *r : l->regions()) r->prepare_fill_surfaces();
    fill_surfaces("prepared", o);
    o->discover_vertical_shells();
    fill_surfaces("vertical", o);
    o->discover_horizontal_shells();
    fill_surfaces("horizontal", o);
    o->process_external_surfaces();
    fill_surfaces("external", o);
    std::vector<const ExPolygons *> islands;
    for (Layer *l : o->m_layers) islands.emplace_back(&l->lslices);
    size_t bodies = 0;
    auto ids = connected_bodies(islands, bodies, nullptr);
    name("bodies");
    put(" %zu", bodies);
    for (auto &layer : ids) { out += " /"; for (size_t id : layer) put(" %zu", id); }
    // What bridge_over_infill() builds on.
    o->m_separated_body_bboxes.assign(bodies, BoundingBox());
    for (size_t i = 0; i < o->m_layers.size(); ++i) {
        Layer *l = o->m_layers[i];
        for (size_t a = 0; a < l->lslices.size(); ++a) o->m_separated_body_bboxes[ids[i][a]].merge(l->lslices_bboxes[a]);
        l->lslices_separated_component_ids = ids[i];
    }
    o->bridge_over_infill();
    fill_surfaces("bridges", o);
    o->combine_infill();
    fill_surfaces("combined", o);
    // Random infill angles draw from rand().
    for (Layer *l : o->m_layers) { srand(1); l->make_fills(&o->m_adaptive_fill_octrees, o->m_lightning_generator.get()); }
    each("fills", [](LayerRegion *r) { extrusions(r->fills); });
    for (Layer *l : o->m_layers) { srand(1); l->make_ironing(); }
    each("ironed", [](LayerRegion *r) { extrusions(r->fills); });
    for (Layer *l : o->m_layers) { l->simplify_wall_extrusion_path(); l->simplify_infill_extrusion_path(); }
    each("simple_walls", [](LayerRegion *r) { extrusions(r->perimeters); });
    each("simple_fills", [](LayerRegion *r) { extrusions(r->fills); });
    o->detect_overhangs_for_lift();
    name("overhangs");
    for (Layer *l : o->m_layers) shapes(l->loverhangs);
}
static bool run_steps;
static void dump(Print &print, const Model &model) {
    size_t base = model.id().id;
    config("print", print.m_config);
    config("object", print.m_default_object_config);
    config("region", print.m_default_region_config);
    config("full", print.m_full_print_config);
    config("original", print.m_ori_full_print_config);
    name("shrinkage");
    for (int i = 0; i < 3; ++i) bits(print.m_shrinkage_compensation[i]);
    put(" %d %d", print.m_same_shrinkage_compensations, print.m_support_used);
    numbers("filaments", print.object_extruders());
    numbers("all_filaments", print.extruders(true));
    std::map<size_t, int> index;
    for (auto *o : model.objects) for (size_t i = 0; i < o->volumes.size(); ++i) index[o->volumes[i]->id().id] = i;
    for (PrintObject *o : print.m_objects) {
        name("OBJECT");
        for (int i = 0; i < 12; ++i) bits(o->m_trafo(i / 4, i % 4));
        name("place");
        put(" %" PRId64 " %" PRId64, int64_t(o->m_center_offset.x()), int64_t(o->m_center_offset.y()));
        for (int i = 0; i < 3; ++i) put(" %" PRId64, int64_t(o->m_size[i]));
        bits(o->m_max_z);
        for (auto &i : o->m_instances) {
            auto &all = i.model_instance->get_object()->instances;
            put(" %d,%" PRId64 ",%" PRId64, int(std::find(all.begin(), all.end(), i.model_instance) - all.begin()), int64_t(i.shift.x()), int64_t(i.shift.y()));
        }
        config("config", o->m_config);
        auto &regions = *o->m_shared_regions;
        for (auto &r : regions.all_regions) {
            config("REGION", r->config());
            put(" %d", r->gradient_volume_id().valid() ? index[r->gradient_volume_id().id] : -1);
        }
        auto id = [](const PrintRegion *r) { return r ? r->print_object_region_id() : -1; };
        for (auto &range : regions.layer_ranges) {
            name("RANGE");
            bits(range.layer_height_range.first);
            bits(range.layer_height_range.second);
            for (auto &v : range.volumes) {
                put(" / %d", index[v.volume_id.id]);
                for (int i = 0; i < 6; ++i) bits(i < 3 ? v.bbox.min()[i] : v.bbox.max()[i - 3]);
            }
            for (auto &v : range.volume_regions) put(" v%d,%d,%d", index[v.model_volume->id().id], v.parent, id(v.region));
            for (auto &v : range.painted_regions) put(" p%u,%d,%d", v.extruder_id, v.parent, id(v.region));
            for (auto &v : range.fuzzy_skin_painted_regions) put(" f%d,%d,%d", int(v.parent_type), v.parent, id(v.region));
        }
        const SlicingParameters &p = o->m_slicing_params;
        name("slicing");
        put(" %zu %zu", p.base_raft_layers, p.interface_raft_layers);
        for (double v : {p.layer_height, p.min_layer_height, p.max_layer_height, p.max_suport_layer_height, p.first_print_layer_height, p.first_object_layer_height, p.gap_raft_object, p.gap_object_support, p.gap_support_object, p.object_print_z_min, p.object_print_z_max, p.object_print_z_uncompensated_max, p.object_shrinkage_compensation_z}) bits(v);
        name("slice");
        try { o->slice(); } catch (const std::exception &e) { put(" error "); out += json(e.what()).dump(); continue; }
        for (Layer *l : o->m_layers) {
            name("LAYER");
            put(" %zu", l->id());
            bits(l->slice_z); bits(l->print_z); bits(l->height);
            shapes(l->lslices);
            for (auto &b : l->lslices_bboxes) put(" [%" PRId64 " %" PRId64 " %" PRId64 " %" PRId64 "]", int64_t(b.min.x()), int64_t(b.min.y()), int64_t(b.max.x()), int64_t(b.max.y()));
            for (LayerRegion *r : l->regions()) {
                put(" /");
                shapes(to_expolygons(r->slices.surfaces));
                shapes(r->raw_slices);
            }
        }
        for (auto &v : o->firstLayerObjSliceByVolume) {
            name("VOLUME");
            put(" %d", index[v.volume_id.id]);
            for (auto &e : v.slices) shapes(e);
        }
        for (auto &g : o->firstLayerObjSliceByGroups) {
            name("GROUP");
            put(" %d", g.groupId);
            for (auto &v : g.volume_ids) put(",%d", index[v.id]);
            shapes(g.slices);
        }
        if (run_steps) try { steps(o); } catch (const std::exception &e) { put(" error "); out += json(e.what()).dump(); }
    }
}
int main() {
    std::ios::sync_with_stdio(false);
    boost::log::core::get()->set_logging_enabled(false);
    tbb::global_control threads(tbb::global_control::max_allowed_parallelism, 1);
    for (std::string line; std::getline(std::cin, line);) {
        json r = json::parse(line);
        out.clear();
        run_steps = r.contains("steps");
        Print print;
        print.set_status_silent();
        print.is_BBL_printer() = r["bbl"].get<bool>();
        for (auto &pass : r["passes"]) {
            name("APPLY");
            DynamicPrintConfig c = DynamicPrintConfig::full_print_config();
            try {
                deserialize(c, pass["config"]);
                Model model = read_model(pass["objects"]);
                print.apply(model, c);
                dump(print, print.m_model);
            } catch (const std::exception &e) { name("error "); out += json(e.what()).dump(); }
        }
        std::cout << out.substr(1) << '\n';
    }
}
