// Dump SLAPrint inputs to the merge step and its actual output separately.
#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "SLAPrint.hpp"
#include "Model.hpp"
#include "Format/SL1.hpp"
#include <fstream>
#include <iomanip>
#include <tbb/global_control.h>
using namespace Slic3r;

static void polygons(std::ostream &out, const ExPolygons &polys) {
    auto ring = [&](const Polygon &p) {
        out << ' ' << p.points.size();
        for (const auto &v : p.points) out << ' ' << v.x() << ' ' << v.y();
    };
    out << ' ' << polys.size();
    for (const auto &p : polys) {
        out << ' ' << p.holes.size();
        ring(p.contour);
        for (const auto &hole : p.holes) ring(hole);
    }
}

int main(int argc, char **argv) {
    tbb::global_control threads(tbb::global_control::max_allowed_parallelism, atoi(argv[1]));
    if (argc == 3) {
        DynamicPrintConfig imported;
        indexed_triangle_set mesh;
        import_sla_archive(argv[2], Vec2i32{2,2}, mesh, imported);
        if (mesh.vertices.empty() || mesh.indices.empty()) return 4;
        auto bits = [](float a) { uint32_t b; std::memcpy(&b,&a,sizeof(b)); return b; };
        std::cout << std::hex;
        for (const auto &v : mesh.vertices)
            std::cout << bits(v.x()) << ' ' << bits(v.y()) << ' ' << bits(v.z()) << '\n';
        std::cout << std::dec;
        for (const auto &f : mesh.indices) std::cout << f.x() << ' ' << f.y() << ' ' << f.z() << '\n';
        std::cout << "PROFILE\n";
        for (const auto &key : imported.keys())
            std::cout << key << " = " << imported.opt_serialize(key) << '\n';
        return 0;
    }
    std::ofstream input(argv[2]), answer(argv[3]);
    input << std::setprecision(17);
    double x, y, z;
    std::string fill, fast, slow, initial, normal, fade, supports, pad;
    while (std::cin >> x >> y >> z >> fill >> fast >> slow >> initial >> normal >> fade >> supports >> pad) {
        Model model;
        auto obj = model.add_object("cube", "cube.stl", make_cube(x,y,z));
        obj->add_instance();
        DynamicPrintConfig cfg;
        cfg.apply(SLAFullPrintConfig::defaults());
        cfg.set_deserialize_strict("supports_enable", supports);
        cfg.set_deserialize_strict("pad_enable", pad);
        cfg.set_deserialize_strict("area_fill", fill);
        cfg.set_deserialize_strict("fast_tilt_time", fast);
        cfg.set_deserialize_strict("slow_tilt_time", slow);
        cfg.set_deserialize_strict("initial_exposure_time", initial);
        cfg.set_deserialize_strict("exposure_time", normal);
        cfg.set_deserialize_strict("faded_layers", fade);
        if (argc == 5) {
            int variant = std::getenv("SLA_VARIANT") ? atoi(std::getenv("SLA_VARIANT")) : 0;
            cfg.set_deserialize_strict("display_orientation", variant & 1 ? "landscape" : "portrait");
            cfg.set_deserialize_strict("display_mirror_x", variant & 2 ? "0" : "1");
            cfg.set_deserialize_strict("display_mirror_y", variant & 4 ? "1" : "0");
            cfg.set_deserialize_strict("gamma_correction", variant & 8 ? "1.8" : "1");
            cfg.set_deserialize_strict("display_pixels_x", "320");
            cfg.set_deserialize_strict("display_pixels_y", "180");
        }
        SL1Archive archive;
        SLAPrint print;
        if (argc == 5) print.set_printer(&archive);
        print.apply(model,cfg);
        print.process();
        if (argc == 5) archive.export_print(argv[4], print, "Resin");
        const auto &p = print.printer_config();
        input << p.display_width.getFloat() << ' ' << p.display_height.getFloat() << ' '
              << p.area_fill.getFloat() << ' ' << p.fast_tilt_time.getFloat() << ' ' << p.slow_tilt_time.getFloat()
              << ' ' << print.material_config().initial_exposure_time.getFloat() << ' '
              << print.material_config().exposure_time.getFloat() << ' ' << print.default_object_config().faded_layers.getInt()
              << ' ' << print.print_layers().size();
        for (const auto &layer : print.print_layers()) {
            if (layer.slices().size() != 1) return 2;
            const auto &record = layer.slices().front().get();
            const auto &inst = record.print_obj()->instances().front();
            if (inst.rotation != 0 || inst.shift.x() || inst.shift.y() || record.print_obj()->is_left_handed()) return 3;
            input << ' ' << record.layer_height();
            polygons(input,record.get_slice(soModel));
            polygons(input,record.get_slice(soSupport));
            polygons(answer,layer.transformed_slices());
        }
        input << '\n';
        auto bits = [&](double v) {
            uint64_t b;
            std::memcpy(&b,&v,sizeof(b));
            answer << ' ' << std::hex << b << std::dec;
        };
        const auto &s = print.print_statistics();
        answer << ' ' << s.fast_layers_count << ' ' << s.slow_layers_count;
        bits(s.estimated_print_time);
        bits(s.objects_used_material);
        bits(s.support_used_material);
        for (auto t : s.layers_times) bits(t);
        answer << '\n';
    }
    return input && answer && std::cin.eof() ? 0 : 1;
}
