#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include <iostream>
#include <tbb/global_control.h>
#include <cstring>
#include <boost/log/core.hpp>
#include "Model.hpp"
#define private public
#define protected public
#include "Print.hpp"
#undef private
#undef protected
#include "GCode/SeamPlacer.cpp"
#include "GCode/AvoidCrossingPerimeters.cpp"
#include "GCode/RetractWhenCrossingPerimeters.hpp"
using namespace Slic3r;
using namespace Slic3r::SeamPlacerImpl;

unsigned bits(float x) {
    unsigned u;
    memcpy(&u, &x, 4);
    return u;
}

static void walls(int width, int height, int inset, int flags, int seam = -1, int modifier = 0, bool scarf = false) {
    Model model;
    for (int n = 0; n < 1 + bool(flags & 1); ++n) {
        auto obj = model.add_object();
        auto part = obj->add_volume(make_cube(width + n, height, seam < 0 ? 0.6 : 1.6), ModelVolumeType::MODEL_PART);
        if (flags & 2) {
            part->seam_facets.set_triangle_from_string(5, "4");
            part->seam_facets.set_triangle_from_string(8, "8");
        }
        if (modifier) {
            auto kind = ModelVolumeType(int(ModelVolumeType::PRECISE_SEAM_CENTER) + (modifier - 1) % 6);
            int test = (modifier - 1) / 6;
            auto zone = obj->add_volume(make_cube(test == 2 ? 80 : 3.5, test >= 2 ? 80 : 4, 2), kind);
            if (test) {
                obj->name = "plate";
                zone->name = "zone";
                zone->set_offset(Vec3d(test == 2 ? -30 : width / 2., test == 1 ? height / 2. : -30., 0.8));
            } else
                zone->set_offset(Vec3d(width / 2., height, 0.8));
        }
        if (inset) {
            auto cut = obj->add_volume(make_cube(4, 4, 2), ModelVolumeType::NEGATIVE_VOLUME);
            cut->set_offset(Vec3d(inset == 2 ? width : width / 2., height / 2., 0.3));
        }
        for (int k = 0; k < 1 + bool(flags & 4); ++k)
            obj->add_instance()->set_offset(Vec3d(50 * n + 10, 50 * k + 10, 0));
    }
    Print print;
    print.set_status_silent();
    auto config = DynamicPrintConfig::full_print_config();
    config.set_deserialize_strict("spiral_mode", flags & 8 ? "1" : "0");
    config.set_deserialize_strict("wall_loops", flags & 8 ? "1" : "3");
    config.set_deserialize_strict("wall_generator", flags & 16 ? "arachne" : "classic");
    if (seam >= 0) {
        const char *modes[] = {"nearest", "aligned", "aligned_back", "back", "random"};
        config.set_deserialize_strict("seam_position", modes[seam]);
        config.set_deserialize_strict("staggered_inner_seams", flags & 32 ? "1" : "0");
    }
    print.apply(model, config);
    std::cout << "W";
    for (PrintObject *o : print.m_objects) {
        o->slice();
        for (auto l : o->layers())
            l->restore_untyped_slices();
        for (auto l : o->layers())
            l->anchor_bridges_in_neighbours();
        for (auto l : o->layers()) {
            l->make_perimeters();
            if (seam != -1)
                continue;
            for (bool inner : {false, true}) {
                AvoidCrossingPerimeters::Boundary boundary;
                init_boundary(&boundary, to_polygons(inner ? get_boundary(*l, get_perimeter_spacing(*l)) : l->lslices),
                              {Point(-16000000, -16000000), Point(16000000, 16000000)});
                RetractWhenCrossingPerimeters retract{};
                for (int j = 0; j < 4; ++j) {
                    Point a(-width * 500000 + 170231 + j * 702113, (flags * 712387 + j * 1098373) % 8000000 - 4000000);
                    Point b(width * 500000 - 81327 - j * 713233, (height * 709931 + j * 729331) % 8000000 - 4000000);
                    Polyline path;
                    auto count = avoid_perimeters(boundary, a, b, *l, path);
                    std::cout << " T" << count << ' ' << retract.travel_inside_internal_regions(*l, Polyline({a, b}))
                              << ' ' << retract.travel_inside_internal_regions(*l, path);
                    for (auto &p : path.points)
                        std::cout << ' ' << p.x() << ' ' << p.y();
                }
            }
            std::vector<const LayerRegion *> regions;
            std::vector<std::optional<bool>> holes;
            auto polygons = extract_perimeter_polygons(l, regions, holes, flags & 32);
            std::cout << " L" << polygons.size();
            for (size_t i = 0; i < polygons.size(); ++i) {
                auto &poly = polygons[i];
                std::cout << ' ' << (holes[i] ? int(*holes[i]) : -1) << ' ' << poly.size();
                for (auto &p : poly.points)
                    std::cout << ' ' << p.x() << ' ' << p.y();
                if (poly.empty())
                    continue;
                bool reversed = poly.make_counter_clockwise();
                std::vector<float> lens;
                for (size_t j = 0; j < poly.size(); ++j)
                    lens.push_back((unscale(poly[j]) - unscale(poly[(j + 1) % poly.size()])).norm());
                lens.back() = std::max(0.1f, lens.back());
                for (float a : calculate_polygon_angles_at_vertices(poly, lens, 0.4f))
                    std::cout << ' ' << bits(reversed ? -a : a);
                Polygon box({Point(-2000000, -30000000), Point(2500000, -30000000), Point(2500000, 30000000),
                             Point(-2000000, 30000000)});
                auto segments = PreciseSeam::extract_perimeter_segments(
                    PreciseSeam::PreparedPerimeter(poly), PreciseSeam::prepare_modifier_regions({ExPolygon(box)}),
                    ModelVolumeType::PRECISE_SEAM_CENTER);
                std::cout << " S" << segments.valid << segments.full_containment << ' ' << segments.discarded_fragments;
                for (auto &s : segments.segments) {
                    auto &p = s.polyline.points;
                    std::cout << ' ' << p.front().x() << ' ' << p.front().y() << ' ' << p.back().x() << ' '
                              << p.back().y();
                }
            }
        }
    }
    if (seam == -2) {
        struct Driver : GCode {
            void prepare(const Layer *layer, int flags) {
                m_layer = layer;
                m_config.z_hop.values = {flags & 1 ? .4 : 0.};
                m_writer.set_extruders({0});
                m_writer.toolchange(0, 0);
            }
            void start(Point a, int j) {
                set_last_pos(a);
                m_config.max_travel_detour_distance.value = j == 0 ? 0. : j == 1 ? 0.1 : 50.;
                m_config.max_travel_detour_distance.percent = j > 1;
            }
        };
        for (auto o : print.m_objects)
            for (auto l : o->layers()) {
                Driver g;
                g.prepare(l, flags);
                AvoidCrossingPerimeters planner;
                planner.init_layer(*l);
                auto shift = o->instances().front().shift;
                g.set_origin(unscale(shift));
                for (int j = 0; j < 5; ++j) {
                    bool outside = j >= 3;
                    planner.use_external_mp(outside);
                    Point a(-width * 500000 + 170231 + j * 702113, (flags * 712387 + j * 1098373) % 8000000 - 4000000);
                    Point b(width * 500000 - 81327 - j * 713233, (height * 709931 + j * 729331) % 8000000 - 4000000);
                    g.start(a, j);
                    bool wipe = false;
                    auto path = planner.travel_to(g, b, &wipe);
                    std::cout << " D" << wipe;
                    for (auto p : path.points)
                        std::cout << ' ' << p.x() << ' ' << p.y();
                }
            }
    }
    if (seam >= 0) {
        SeamPlacer placer;
        placer.init(print, [] {});
        if (modifier > 6) {
            std::cout << " " << placer.precise_seam_warning() << "!\n";
            return;
        }
        for (PrintObject *o : print.m_objects) {
            auto &layers = placer.m_seam_per_object.at(o).layers;
            for (size_t i = 0; i < layers.size(); ++i) {
                auto &layer = layers[i];
                for (auto &p : layer.perimeters) {
                    auto pos = p.finalized ? p.final_seam_position : layer.points[p.seam_index].position;
                    std::cout << " P" << p.end_index - p.start_index << ' ' << p.seam_index << ' ' << p.finalized << ' '
                              << bits(pos.x()) << ' ' << bits(pos.y());
                }
                auto l = o->layers()[i];
                for (auto r : l->regions())
                    for (auto e : r->perimeters.entities)
                        if (e->is_collection())
                            for (auto a : static_cast<ExtrusionEntityCollection *>(e)->entities)
                                if (a->is_loop()) {
                                    ExtrusionLoop loop = *static_cast<ExtrusionLoop *>(a);
                                    float overhang = 0;
                                    placer.place_seam(l, loop, Point(3700000, -1210000), overhang);
                                    auto q = loop.first_point();
                                    std::cout << " X" << q.x() << ' ' << q.y() << ' ' << loop.paths.size();
                                    if (scarf) {
                                        if (i == 0 && std::getenv("ORCA_SEAM_TRACE_FIRST"))
                                            std::cerr << bits(overhang) << '\n';
                                        bool enable = ((flags & 1) || !(loop.loop_role() & elrHole)) && !(flags & 8) &&
                                                      !(flags & 4) && i > 0 &&
                                                      (loop.role() == erExternalPerimeter ||
                                                       (loop.role() == erPerimeter && (flags & 32)));
                                        if (enable && (flags & 2))
                                            enable = loop.is_smooth((flags & 16 ? 60. : 120.) * M_PI / 180., 0.4) &&
                                                     overhang < 25. * 0.01f * 0.42;
                                        std::cout << " S" << enable;
                                        if (i)
                                            std::cout << ' ' << bits(overhang);
                                    }
                                }
            }
        }
    }
    std::cout << '\n';
}

static void curve(int count, int segments) {
    std::vector<Vec2f> xy(count);
    std::vector<float> z(count), weights(count);
    for (int i = 0; i < count; ++i)
        std::cin >> xy[i].x() >> xy[i].y() >> z[i] >> weights[i];
    auto fit = Geometry::fit_cubic_bspline(xy, z, weights, segments);
    std::cout << "C";
    for (float v : z) {
        Vec2f p = fit.get_fitted_value(v);
        std::cout << ' ' << bits(p.x()) << ' ' << bits(p.y());
    }
    std::cout << '\n';
}

int main() {
    boost::log::core::get()->set_logging_enabled(false);
    tbb::global_control limit(tbb::global_control::max_allowed_parallelism, 1);
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    int mode, vertex, direction, flags;
    double radius;
    while (std::cin >> mode >> vertex >> direction >> radius >> flags) {
        if (mode == -6) {
            walls(vertex, direction, int(radius), flags, -2);
            continue;
        }
        if (mode == -4) {
            auto mesh = its_make_cube(vertex, direction, radius);
            its_short_edge_collpase(mesh, flags);
            std::cout << "M";
            for (auto v : mesh.vertices)
                for (auto x : v)
                    std::cout << ' ' << bits(x);
            std::cout << " F";
            for (auto f : mesh.indices)
                for (auto x : f)
                    std::cout << ' ' << x;
            std::cout << '\n';
            continue;
        }
        if (mode == -3 || mode == -5) {
            walls(vertex, direction, int(radius), flags % 64, flags / 64 % 5, flags / 320, mode == -5);
            continue;
        }
        if (mode == -2) {
            curve(vertex, direction);
            continue;
        }
        if (mode == -1) {
            walls(vertex, direction, int(radius), flags);
            continue;
        }
        SeamContour::Layers layers(2);
        Perimeter loop;
        loop.exact_enforced_ends = flags & 1;
        loop.exact_blocked_ends = flags & 2;
        std::vector<SeamCandidate> points;
        for (auto &layer : layers) {
            size_t count;
            std::cin >> count;
            layer.resize(count);
            for (auto &c : layer) {
                size_t n;
                std::cin >> c.hole >> c.reliable >> c.width >> c.nozzle >> n;
                c.points.resize(n);
                for (auto &p : c.points) {
                    std::cin >> p.x() >> p.y();
                    if (&layer == &layers[direction < 0] && &c == &layer.front()) {
                        float angle, visibility, overhang, embedded;
                        int paint, center;
                        std::cin >> angle >> visibility >> overhang >> embedded >> paint >> center;
                        points.emplace_back(Vec3f(p.x(), p.y(), 0.2f), loop, angle, EnforcedBlockedSeamPoint(paint));
                        auto &a = points.back();
                        a.visibility = visibility;
                        a.overhang = overhang;
                        a.embedded_distance = embedded;
                        a.central_enforcer = center;
                        loop.flow_width = c.width;
                    }
                }
            }
        }
        loop.end_index = points.size();
        auto projected = place_on_loop(points, vertex, Vec3f(3, -2, 0.2));
        auto result = SeamContour::Resolver(std::move(layers)).resolve(direction < 0, 0, vertex, direction, radius);
        std::cout << int(result.outcome) << ' ' << int(result.method) << ' ' << result.uncertain;
        for (auto i : result.contours)
            std::cout << ' ' << i;
        if (mode == spRandom)
            pick_random_seam_point(points, 0);
        else if (mode == spNearest)
            loop.seam_index = pick_nearest_seam_point_index(points, 0, {3, -2});
        else
            pick_seam_point(points, 0, SeamComparator(SeamPosition(mode)));
        Vec3f p = loop.finalized ? loop.final_seam_position : points[loop.seam_index].position;
        std::cout << " | " << loop.seam_index << ' ' << bits(p.x()) << ' ' << bits(p.y()) << ' '
                  << bits(enforced_corner_influence(points, vertex, 0.4f, 0.8f)) << ' ' << bits(projected.x()) << ' '
                  << bits(projected.y());
        indexed_triangle_set mesh;
        float w = points[1].position.x(), h = points[2].position.y();
        mesh.vertices = {{0, 0, 0}, {w, 0, 0}, {w, h, 0}, {0, h, 0}, {0, h, 1}, {w, h, 1}};
        mesh.indices = {{0, 1, 2}, {0, 2, 3}, {3, 2, 5}, {3, 5, 4}};
        auto tree = AABBTreeIndirect::build_aabb_tree_over_indexed_triangle_set(mesh.vertices, mesh.indices);
        auto samples = sample_its_uniform_parallel(8, mesh);
        auto visibility = raycast_visibility(tree, mesh, samples, flags & 1 ? 2 : 4, SeamPosition(mode));
        for (size_t i = 0; i < 8; ++i) {
            auto p = samples.positions[i];
            std::cout << ' ' << samples.triangle_indices[i] << ' ' << bits(p.x()) << ' ' << bits(p.y()) << ' '
                      << bits(p.z()) << ' ' << bits(visibility[i]);
        }
        std::cout << '\n';
    }
}
