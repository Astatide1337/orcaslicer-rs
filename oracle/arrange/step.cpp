// Single selected plate, with the CLI's real model setters and tower footprint.
#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "Model.hpp"
#include "ModelArrange.hpp"
#include "PrintConfig.hpp"
#include "GCode/WipeTowerEstimate.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
using namespace Slic3r::arrangement;
uint64_t bits(double v) {
    uint64_t b;
    memcpy(&b, &v, 8);
    return b;
}
#include "Orient.hpp"
// Additional CLI paths. Use the reference Model, ArrangePolygon setters and
// nester. PartPlate's grid conversion and membership tests are GUI-only.
void layout(int mode, int side, int count, int small, int avoid, int x, int y, DynamicPrintConfig cfg) {
    if (mode == -4) {
        orientation::OrientMeshs meshes(1);
        auto &m = meshes.front();
        indexed_triangle_set its;
        its.vertices = {{0, 0, 0}, {float(side), 0, 0}, {0, float(count), 0}, {float(x), float(y), float(small)}};
        its.indices = {{0, 2, 1}, {0, 1, 3}, {1, 2, 3}, {2, 0, 3}};
        m.mesh = TriangleMesh(std::move(its));
        m.has_cooling_fan = true;
        m.cooling_direction = Vec3d(avoid == 1 ? 1 : -1, 0, 0);
        orientation::OrientParams params;
        params.parallel = true;
        params.progressind = [](unsigned, std::string) {};
        orientation::orient(meshes, {}, params);
        std::cout << "RESULT";
        for (int j = 0; j < 3; ++j)
            for (int i = 0; i < 3; ++i)
                std::cout << ' ' << bits(m.rotation_matrix_vertical(i, j));
        std::cout << std::endl;
        return;
    }
    cfg.set_key_value("printable_area", new ConfigOptionPoints({{0, 0}, {200, 0}, {200, 200}, {0, 200}}));
    const bool repeat = mode == -2, assembly = mode == -3;
    Model model;
    ArrangePolygons items, fixed, outside;
    for (int j = 0; j < count + (repeat ? 0 : 1); j++) {
        auto obj = model.add_object();
        obj->name = std::to_string(j);
        double size = j == count ? small : side;
        obj->add_volume(TriangleMesh(its_make_cube(size, size, 10.)));
        auto inst = obj->add_instance();
        if (j == count && assembly) {
            inst->set_offset(Vec3d(240 + x, y, 0));
            continue;
        }
        inst->printable = j < count;
        auto &group = inst->printable ? items : outside;
        auto a = get_instance_arrange_poly(inst, cfg);
        a.itemid = group.size();
        group.push_back(a);
    }
    ArrangeParams p;
    p.parallel = false;
    p.allow_rotations = false;
    p.allow_multi_materials_on_same_plate = true;
    p.avoid_extrusion_cali_region = avoid;
    p.min_obj_distance = 0;
    p.printable_height = 240;
    if (assembly && avoid) {
        ArrangePolygon a;
        a.is_extrusion_cali_object = a.is_virt_object = true;
        a.bed_idx = 0;
        a.height = 1;
        a.poly.contour = BoundingBox(Point(scaled(18.), 0), Point(scaled(240.), scaled(15.))).polygon();
        fixed.push_back(a);
    }
    update_arrange_items(items, fixed, &cfg, p);
    auto bed = get_shrink_bedpts(&cfg, p);
    arrange(items, fixed, bed, p);
    arrange(outside, {}, bed, p);
    int plates = assembly ? 2 : 1;
    if (!repeat && !assembly)
        for (auto &a : items)
            plates = std::max(plates, a.bed_idx + 1);
    int cols = std::ceil(std::sqrt(plates));
    auto origin = [](int i, int cols) { return Vec3d((i % cols) * 240, -(i / cols) * 240, 0); };
    auto apply = [&](ArrangePolygon &a) {
        if (a.bed_idx >= 0) {
            auto v = origin(a.bed_idx, cols);
            a.translation += Point(scaled(v.x()), scaled(v.y()));
            a.apply();
        }
    };
    bool restore = repeat && std::count_if(items.begin(), items.end(), [](auto &a) { return a.bed_idx == 0; }) <= 1;
    bool failed = assembly && std::any_of(items.begin(), items.end(), [](auto &a) { return a.bed_idx != 0; });
    if (restore)
        while (model.objects.size() > 1)
            model.delete_object(model.objects.size() - 1);
    if (!restore && !failed) {
        for (auto &a : items) {
            if (repeat && a.bed_idx > 0)
                a.bed_idx = plates;
            apply(a);
        }
        for (auto &a : outside) {
            a.bed_idx = plates;
            apply(a);
        }
        if (!assembly)
            std::sort(model.objects.begin(), model.objects.end(),
                      [](auto a, auto b) { return a->instances[0]->arrange_order < b->instances[0]->arrange_order; });
    }
    std::cout << "RESULT " << (failed ? -21 : 0) << ' ' << plates;
    auto u = plates == cols * cols ? origin(plates + cols - 1, cols + 1) : origin(plates, cols);
    for (auto obj : model.objects) {
        auto inst = obj->instances[0];
        auto b = obj->instance_convex_hull_bounding_box(inst);
        int owner = -1;
        for (int i = 0; i < plates; i++) {
            auto v = origin(i, cols);
            if (BoundingBoxf3(v, v + Vec3d(200, 200, 240)).intersects(b)) {
                owner = i;
                break;
            }
        }
        bool unprintable = owner < 0 && u.x() <= b.min.x() && u.y() >= b.min.y();
        std::cout << ' ' << owner << ' ' << unprintable;
        for (int i = 0; i < 3; i++)
            std::cout << ' ' << bits(inst->get_offset()[i]);
    }
    std::cout << std::endl;
}
// Replay the scaled contours just before the CLI calls arrange().
void contours(int size, int n, int k, int seq, int rotate, int height) {
    ArrangeParams p;
    p.parallel = false;
    p.is_seq_print = seq;
    p.allow_rotations = rotate;
    p.printable_height = height;
    std::cin >> p.clearance_height_to_rod >> p.clearance_height_to_lid >> p.allow_multi_materials_on_same_plate;
    Points bed(size);
    for (auto &v : bed)
        std::cin >> v.x() >> v.y();
    ArrangePolygons a(n), b(k);
    for (auto list : {&a, &b})
        for (auto &item : *list) {
            int id, count;
            std::cin >> item.bed_idx >> item.inflation >> item.height >> item.rotation >> item.is_wipe_tower >>
                item.first_bed_temp >> id >> count;
            item.is_virt_object = list == &b;
            item.extrude_ids = {id};
            item.poly.contour.points.resize(count);
            for (auto &v : item.poly.contour.points)
                std::cin >> v.x() >> v.y();
        }
    arrange(a, b, bed, p);
    std::cout << "RESULT";
    for (auto &item : a)
        std::cout << ' ' << item.bed_idx << ' ' << item.translation.x() << ' ' << item.translation.y() << ' '
                  << bits(item.rotation);
    std::cout << std::endl;
}
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    auto defaults = DynamicPrintConfig::full_print_config();
    int width, depth, seq, exclude, tools, n, rotate;
    while (std::cin >> width >> depth >> seq >> exclude >> tools >> n >> rotate) {
        if (width == -5) {
            contours(depth, seq, exclude, tools, n, rotate);
            continue;
        }
        if (width < 0) {
            layout(width, depth, seq, exclude, tools, n, rotate, defaults);
            continue;
        }
        Model model;
        auto config = defaults;
        config.set_key_value(
            "printable_area",
            new ConfigOptionPoints({{0, 0}, {double(width), 0}, {double(width), double(depth)}, {0, double(depth)}}));
        config.set_key_value("filament_colour", new ConfigOptionStrings(std::vector<std::string>(tools, "#FFFFFF")));
        config.set_deserialize_strict("layer_height", "0.2");
        config.set_deserialize_strict("purge_in_prime_tower", "0");
        config.set_deserialize_strict("prime_tower_brim_width", "3");
        config.set_deserialize_strict("prime_tower_width", "30");
        config.set_deserialize_strict("print_sequence", seq ? "by object" : "by layer");
        ArrangePolygons items, fixed;
        int height = 0;
        for (int j = 0; j < n; j++) {
            int x, y, z, copies;
            std::cin >> x >> y >> z >> copies;
            // PartPlate::estimate_wipe_tower_footprint counts only fully contained instances.
            // These cubes start at (0,0), as does the optional exclusion rectangle.
            if (!exclude && x <= width && y <= depth)
                height = std::max(height, z);
            auto *obj = model.add_object();
            obj->name = std::to_string(j);
            obj->add_volume(TriangleMesh(its_make_cube(x, y, z)));
            obj->config.set("extruder", j % tools + 1);
            for (int k = 0; k < copies; k++) {
                auto a = get_instance_arrange_poly(obj->add_instance(), config);
                a.itemid = items.size();
                items.emplace_back(std::move(a));
            }
        }
        ArrangeParams p;
        p.allow_rotations = rotate;
        p.allow_multi_materials_on_same_plate = true;
        p.parallel = false;
        p.is_seq_print = seq;
        p.clearance_height_to_rod = 25;
        p.clearance_height_to_lid = 80;
        p.clearance_radius = 30;
        p.nozzle_height = 3;
        p.printable_height = 240;
        p.min_obj_distance = 0;
        if (seq)
            p.bed_shrink_x = p.bed_shrink_y = BED_SHRINK_SEQ_PRINT;
        float x = 120, y = 135;
        if (!seq && tools > 1) {
            std::vector<unsigned> ids;
            for (int i = 0; i < tools; i++)
                ids.push_back(i);
            auto f = estimate_wipe_tower_footprint(config, resolve_wipe_tower_type(config), ids, 0.2, height);
            float w = f.width, d = f.depth, b = f.brim_width;
            if (y + d + 15 + b > depth)
                y = depth - d - 15 - b;
            if (x + w + 15 + b > width)
                x = width - w - 15 - b;
            x = std::max(15.f, x);
            y = std::max(15.f, y);
            ArrangePolygon tower;
            tower.is_virt_object = tower.is_wipe_tower = true;
            tower.bed_idx = 0;
            tower.poly.contour =
                BoundingBox(Point(scaled(x - b), scaled(y - b)), Point(scaled(x + w + b), scaled(y + d + b))).polygon();
            fixed.push_back(tower);
        }
        if (exclude) {
            ArrangePolygon a;
            a.bed_idx = 0;
            a.is_virt_object = true;
            a.height = 1;
            a.poly.contour = BoundingBox(Point(0, 0), Point(scaled(double(exclude)), scaled(20.))).polygon();
            fixed.push_back(a);
            a.inflation = scaled(1.);
            p.excluded_regions.push_back(a);
        }
        update_arrange_items(items, fixed, &config, p);
        arrange(items, fixed, get_shrink_bedpts(&config, p), p);
        bool failed = std::any_of(items.begin(), items.end(), [](auto &v) { return v.bed_idx != 0; });
        if (!failed) {
            for (auto &v : items)
                v.apply();
            std::sort(model.objects.begin(), model.objects.end(),
                      [](auto a, auto b) { return a->instances[0]->arrange_order < b->instances[0]->arrange_order; });
        }
        std::cout << "RESULT " << (failed ? -21 : 0) << ' ' << bits(x) << ' ' << bits(y);
        for (auto obj : model.objects) {
            std::cout << ' ' << obj->name;
            for (auto inst : obj->instances)
                std::cout << ' ' << bits(inst->get_offset(X)) << ' ' << bits(inst->get_offset(Y)) << ' '
                          << bits(inst->get_rotation(Z));
        }
        std::cout << std::endl;
    }
}
