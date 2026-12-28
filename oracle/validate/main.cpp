#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include <chrono>
#include <iostream>
#include <map>
#include <sstream>
#include <variant>
#include <boost/log/core.hpp>
#include <nlohmann/json.hpp>
#include <tbb/tbb.h>
#include "Model.hpp"
#include "Print.hpp"
using namespace Slic3r;
using json = nlohmann::json;
static void deserialize(DynamicPrintConfig &c, const json &values) {
    for (auto &[k, v] : values.items())
        c.set_deserialize_strict(k, v.get<std::string>());
}
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    tbb::global_control threads(tbb::global_control::max_allowed_parallelism, 1);
    long long ns = 0;
    for (std::string line; std::getline(std::cin, line);) {
        auto q = json::parse(line);
        DynamicPrintConfig c = DynamicPrintConfig::full_print_config();
        deserialize(c, q.at("config"));
        Model model;
        for (auto &v : q.at("objects")) {
            auto o = model.add_object();
            o->name = "part" + std::to_string(model.objects.size());
            if (q.value("tetra", false)) {
                indexed_triangle_set mesh;
                mesh.vertices = {
                    {0, 0, 0}, {v[0].get<float>(), 0, 0}, {0, v[1].get<float>(), 0}, {0, 0, v[2].get<float>()}};
                mesh.indices = {{0, 2, 1}, {0, 1, 3}, {0, 3, 2}, {1, 2, 3}};
                o->add_volume(TriangleMesh(std::move(mesh)));
            } else
                o->add_volume(make_cube(v[0], v[1], v[2]));
            for (auto &[k, s] : v[3].items()) {
                ConfigSubstitutionContext ctx(ForwardCompatibilitySubstitutionRule::Disable);
                o->config.set_deserialize(k, s.get<std::string>(), ctx);
            }
            if (v.size() > 5)
                o->layer_height_profile.set(v[5].get<std::vector<double>>());
            if (q.value("enforcer", false))
                o->add_volume(make_cube(2, 2, 2), ModelVolumeType::SUPPORT_ENFORCER);
            for (auto &p : v[4]) {
                auto i = o->add_instance();
                i->set_rotation(Vec3d(0, 0, p[2]));
                if (p.size() > 3) {
                    Transform3d t = Transform3d::Identity();
                    for (int n = 0; n < 9; ++n)
                        t(n / 3, n % 3) = p[3 + n].get<double>();
                    i->set_transformation(Geometry::Transformation(t));
                }
                i->set_offset(Vec3d(p[0], p[1], 0));
            }
        }
        Print print;
        print.set_status_silent();
        print.is_BBL_printer() = q.value("bbl", false);
        print.apply(model, c);
        // Rust apply has no belt slicing yet. Exercise this flag after apply on both sides.
        if (q.value("belt", false))
            const_cast<PrintConfig &>(print.config()).belt_printer.value = true;
        print.set_check_multi_filaments_compatibility(!q.value("mix", false));
        std::vector<StringObjectException> warnings;
        Polygons collisions;
        std::vector<std::pair<Polygon, float>> heights;
        auto start = std::chrono::steady_clock::now();
        auto err = print.validate(&warnings, &collisions, &heights);
        ns += std::chrono::duration_cast<std::chrono::nanoseconds>(std::chrono::steady_clock::now() - start)
                  .count();
        auto issue = [&](const StringObjectException &e) {
            json id = nullptr;
            if (e.object) {
                int n = 0;
                for (auto o : print.objects()) {
                    if (o == e.object)
                        id = {"print", n};
                    ++n;
                }
                n = 0;
                for (auto o : print.model().objects) {
                    if (o == e.object)
                        id = {"model", n};
                    int j = 0;
                    for (auto i : o->instances) {
                        if (i == e.object)
                            id = {"instance", n, j};
                        ++j;
                    }
                    ++n;
                }
                if (id.is_null())
                    abort();
            }
            return json{e.string, id, e.opt_key, int(e.type), e.is_warning, e.params};
        };
        auto poly = [](const Polygon &p) {
            json a = json::array();
            for (auto &v : p.points)
                a.push_back({v.x(), v.y()});
            return a;
        };
        json w = json::array(), h = w, b = w;
        for (auto &v : warnings)
            w.push_back(issue(v));
        for (auto &v : collisions)
            b.push_back(poly(v));
        for (auto &[p, z] : heights) {
            uint32_t bits;
            memcpy(&bits, &z, 4);
            h.push_back({poly(p), bits});
        }
        std::cout << json{issue(err), w, b, h}.dump() << '\n';
    }
    std::cerr << ns << " ns validate\n";
}
