// Feed real Print::apply and PrintObject::slice results to both brim implementations.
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

// ModelVolume::mmuseg_ts is never initialized. Memory that is zero makes the reference read the paint.
void *operator new(size_t size) {
    if (void *p = calloc(1, size ? size : 1))
        return p;
    throw std::bad_alloc();
}
void operator delete(void *p) noexcept { free(p); }
void operator delete(void *p, size_t) noexcept { free(p); }
#include "Brim.hpp"
#include <chrono>
namespace Slic3r {
double configBrimWidthByVolumeGroups(double, double, std::vector<ModelVolume *>, const ExPolygons &, double &);
}
static uint64_t bits(double d) {
    uint64_t b;
    memcpy(&b, &d, sizeof b);
    return b;
}

static json xy(Point p) { return {p.x(), p.y()}; }
static json rings(const Polygons &ps) {
    json a = json::array();
    for (auto &p : ps) {
        json r = json::array();
        for (auto q : p.points)
            r.push_back(xy(q));
        a.push_back(r);
    }
    return a;
}
static json areas(const ExPolygons &ps) {
    json a = json::array();
    for (auto &p : ps)
        a.push_back(rings(to_polygons(p)));
    return a;
}
static json paths(const ExtrusionEntityCollection &c) {
    json a = json::array();
    for (auto e : c.entities) {
        auto &loop = dynamic_cast<const ExtrusionLoop &>(*e);
        if (loop.paths.size() != 1 || loop.role() != erBrim)
            throw std::runtime_error("unexpected brim loop");
        auto &p = loop.paths.front();
        a.push_back({p.mm3_per_mm, p.width, p.height, rings({Polygon(e->as_polyline().points)})});
    }
    return a;
}
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    tbb::global_control threads(tbb::global_control::max_allowed_parallelism, 1);
    using Clock = std::chrono::steady_clock;
    Clock::duration elapsed{};
    for (std::string line; std::getline(std::cin, line);) {
        json req = json::parse(line);
        Print print;
        print.set_status_silent();
        print.is_BBL_printer() = false;
        Model model;
        auto cfg = DynamicPrintConfig::full_print_config();
        cfg.set_deserialize_strict("combine_brims", req["combine"].get<bool>() ? "1" : "0");
        for (auto &r : req["objects"]) {
            auto &o = *model.add_object();
            ConfigSubstitutionContext ctx(ForwardCompatibilitySubstitutionRule::Disable);
            for (auto &[k, v] : r["config"].items())
                o.config.set_deserialize(k, v.get<std::string>(), ctx);
            double w = r["w"], d = r["d"], h = r["h"];
            o.add_volume(make_cube(w, d, h), ModelVolumeType::MODEL_PART, false);
            if (r["second"].get<bool>()) {
                auto extra = make_cube(3., d / 2, h);
                extra.translate(w + 2., 0., 0.);
                o.add_volume(std::move(extra), ModelVolumeType::MODEL_PART, false);
            }
            if (r["hole"].get<bool>()) {
                auto hole = make_cube(w / 2, d / 2, h);
                hole.translate(w / 4, d / 4, 0);
                o.add_volume(std::move(hole), ModelVolumeType::NEGATIVE_VOLUME, false);
            }
            for (auto &p : r["instances"])
                o.add_instance()->set_offset(Vec3d(p[0], p[1], 0.));
            for (auto &p : r["ears"])
                o.brim_points.emplace_back(p[0], p[1], p[2], p[3]);
        }
        print.apply(model, cfg);
        print.set_plate_origin(Vec3d(req["origin"].get<double>(), 0, 0));
        Model::setPrintSpeedTable(cfg, print.config());
        std::vector<std::pair<ObjectID, unsigned>> order;
        std::vector<unsigned> tools{0};
        std::map<ObjectID, int> ids;
        json input = req;
        json widths = json::array();
        int i = 0;
        for (auto o : print.m_objects) {
            o->slice();
            auto &r = input["objects"][i];
            ids[o->id()] = i++;
            order.emplace_back(o->id(), 1);
            auto layer = o->layers().front();
            r["raw"] = areas(layer->lslices);
            for (auto reg : layer->regions())
                r["regions"].push_back(areas(to_expolygons(reg->slices.surfaces)));
            for (auto &g : o->firstLayerObjGroups()) {
                r["groups"].push_back(areas(g.slices));
                std::vector<ModelVolume *> parts;
                for (auto id : g.volume_ids)
                    for (auto v : o->model_object()->volumes)
                        if (v->id() == id)
                            parts.push_back(v);
                double height = 0;
                widths.push_back(bits(configBrimWidthByVolumeGroups(1., Model::findMaxSpeed(o->model_object()), parts,
                                                                    g.slices, height)));
                r["thermal"].push_back(Model::getThermalLength(parts));
            }
            for (auto &inst : o->instances())
                r["shifts"].push_back(xy(inst.shift_without_plate_offset()));
            r["center"] = xy(o->center_offset());
            r["speed"] = Model::findMaxSpeed(o->model_object());
            if (r["tree"].get<bool>()) {
                auto s = o->add_support_layer(0, 0, 0.2, 0.2);
                s->support_type = stInnerTree;
                auto b = get_extents(layer->lslices);
                Point a = b.min - Point(2000000, 2000000);
                s->lslices.emplace_back(
                    Polygon(Points{a, a + Point(3000000, 0), a + Point(3000000, 3000000), a + Point(0, 3000000)}));
                r["support"] = areas(s->lslices);
            } else if (r["normal"].get<bool>()) {
                auto s = o->add_support_layer(0, 0, 0.2, 0.2);
                Point a = get_extents(layer->lslices).min - Point(1000000, 1000000);
                ExtrusionPath path(erSupportMaterial, 0.08, 0.45, 0.2);
                path.polyline = Polyline3(Polyline(Points{a, a + Point(5000000, 0)}));
                s->support_fills.append(path);
                r["fills"] = rings(s->support_fills.polygons_covered_by_spacing());
            }
        }
        Flow f = print.brim_flow();
        input["flow"] = {f.width(), f.height(), f.spacing(), f.nozzle_diameter(), print.skirt_first_layer_height()};
        auto beds = print.get_extruder_printable_polygons();
        input["bed"] = rings(beds.empty() ? Polygons{Model::getBedPolygon()} : beds.front());
        Polygons islands;
        std::map<ObjectID, ExtrusionEntityCollection> objects;
        std::map<ObjectInstanceID, ExtrusionEntityCollection> instances;
        std::map<ObjectInstanceID, ExPolygons> by_instance;
        auto start = Clock::now();
        make_brim(print, print.make_try_cancel(), islands, objects, instances, order, tools, &by_instance);
        elapsed += Clock::now() - start;
        json result = json::array({rings(islands)});
        for (auto o : print.m_objects) {
            auto b = o->firstLayerObjectBrimBoundingBox;
            result.push_back({xy(b.min), xy(b.max)});
        }
        for (auto &[k, a] : by_instance)
            result.push_back({ids[k.object_id], k.instance_id, areas(a)});
        for (auto &[k, c] : instances)
            result.push_back({ids[k.object_id], k.instance_id, paths(c)});
        for (auto &[k, c] : objects)
            result.push_back({ids[k], paths(c)});
        result.push_back(widths);
        std::cout << input.dump() << '\n' << result.dump() << '\n';
    }
    std::cerr << "C++ make_brim " << std::chrono::duration<double>(elapsed).count() << " s\n";
}
