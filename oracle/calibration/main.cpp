#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include <fstream>
#include <tbb/global_control.h>
#include "Print.hpp"
#include "CutUtils.hpp"
#include "Arrange.hpp"
#include "GCode.hpp"
#include "Format/DRC.hpp"
using namespace Slic3r;
#include "helpers.hpp"

// Same option bit dump as oracle/presets/main.cpp.
static std::string exact(const ConfigOption *o) {
    std::string s = o->serialize();
    auto add = [&](double d) {
        uint64_t bits;
        memcpy(&bits, &d, sizeof bits);
        char buf[18];
        snprintf(buf, sizeof buf, "#%016llx", (unsigned long long)bits);
        s += buf;
    };
    if (auto v = dynamic_cast<const ConfigOptionFloat *>(o))
        add(v->value);
    if (auto v = dynamic_cast<const ConfigOptionVector<double> *>(o))
        for (double d : v->values)
            add(d);
    if (auto v = dynamic_cast<const ConfigOptionVector<FloatOrPercent> *>(o))
        for (auto d : v->values)
            add(d.value);
    if (auto v = dynamic_cast<const ConfigOptionPoint *>(o)) {
        add(v->value.x());
        add(v->value.y());
    }
    if (auto v = dynamic_cast<const ConfigOptionPoint3 *>(o)) {
        add(v->value.x());
        add(v->value.y());
        add(v->value.z());
    }
    if (auto v = dynamic_cast<const ConfigOptionPoints *>(o))
        for (auto &p : v->values) {
            add(p.x());
            add(p.y());
        }
    if (auto v = dynamic_cast<const ConfigOptionPointsGroups *>(o))
        for (auto &g : v->values)
            for (auto &p : g) {
                add(p.x());
                add(p.y());
            }
    return s;
}

int main(int argc, char **argv) {
    tbb::global_control limit(tbb::global_control::max_allowed_parallelism, 2);
    DynamicPrintConfig c = DynamicPrintConfig::full_print_config();
    set_resources_dir(argv[5]);
    set_temporary_dir(getenv("TMPDIR") ? getenv("TMPDIR") : "/tmp");
    std::ifstream in(argv[1]);
    Calib_Params params;
    int mode;
    in >> mode >> params.start >> params.end >> params.step >> params.test_model >> params.nozzle_based_resize >>
        params.freqStartX >> params.freqEndX >> params.freqStartY >> params.freqEndY >> params.shaper_type;
    params.mode = CalibMode(mode);
    params.print_numbers = params.mode == CalibMode::Calib_PA_Line && params.test_model == 1;
    std::string line;
    while (getline(in, line))
        if (!line.empty()) {
            size_t pos = line.find('=');
            c.set_deserialize_strict(line.substr(0, pos), line.substr(pos + 1));
        }
    auto before = c;
    auto *printer_config = &c, *print_config = &c, *filament_config = &c;
    Model m;
    const auto center = get_extents(c.option<ConfigOptionPoints>("printable_area")->values).center();
    const bool belt_temp = c.opt_bool("belt_printer") && params.mode == CalibMode::Calib_Temp_Tower;
    auto add_drc = [&]() {
        if (!load_drc(argv[2], &m))
            throw std::runtime_error("DRC load failed");
        auto *o = m.objects.back();
        o->center_around_origin();
        o->add_instance();
        o->translate_instances(Vec3d(center.x(), center.y(), 0));
        o->ensure_on_bed();
    };
    if (belt_temp) {
        if (params.test_model) {
            // Plater::add_model requests LoadModel only. load_model_objects
            // centers objects that have no instances before placing them.
            m = Model::read_from_file(argv[2], nullptr, nullptr, LoadStrategy::LoadModel);
            auto *o = m.objects.front();
            o->center_around_origin();
            o->add_instance();
            o->translate_instances(Vec3d(center.x(), center.y(), 0));
            o->ensure_on_bed();
        }
    } else if (params.mode == CalibMode::Calib_Flow_Rate) {
        m = Model::read_from_file(argv[2], nullptr, nullptr,
                                  LoadStrategy::LoadModel | LoadStrategy::AddDefaultInstances);
        for (auto *obj : m.objects)
            obj->ensure_on_bed();
        m.center_instances_around_point(center);
    } else if (params.mode == CalibMode::Calib_PA_Pattern) {
        const auto bed = get_extents(c.option<ConfigOptionPoints>("printable_area")->values);
        double side = 0.1 * bed.size().maxCoeff();
        auto *cube = m.add_object();
        cube->name = "Cube";
        cube->add_instance();
        cube->add_volume(TriangleMesh(its_make_cube(side, side, side)))->name = "Cube";
        cube->config.set_key_value("extruder", new ConfigOptionInt(1));
        cube->translate(-Vec3d::Constant(side / 2));
        cube->instances.front()->set_offset(Vec3d(center.x(), center.y(), 0));
        cube->ensure_on_bed();
        if (params.test_model) {
            params.speeds = {80, 100};
            params.accelerations = {500, 1000};
        }
    } else {
        add_drc();
    }
    auto model = [&]() -> Model & { return m; };
    auto cut_horizontal = [&](int i, int j, double z, ModelObjectCutAttributes flags) {
        auto *object = m.objects[i];
        const Vec3d offset = object->instances[j]->get_offset();
        Cut cut(object, j, Geometry::translation_transform(z * Vec3d::UnitZ() - offset), flags);
        auto parts = cut.perform_with_plane();
        m.delete_object(size_t(i));
        m.add_object(*parts.at(0))->ensure_on_bed();
    };
    // CalibUtils::update_speed_parameter, one extruder and one variant.
    auto update_speed_parameter = [&](const std::string &key) {
        float nozzle = c.option<ConfigOptionFloats>("nozzle_diameter")->values[0];
        float height = c.opt_float("layer_height");
        float width = c.get_abs_value("line_width", nozzle);
        if (width <= 0.)
            width = Flow::auto_extrusion_width(frPerimeter, nozzle);
        c.option<ConfigOptionFloatsNullable>(key)->values[0] =
            c.option<ConfigOptionFloats>("filament_max_volumetric_speed")->values[0] /
            Flow(width, height, nozzle).mm3_per_mm();
    };
#include "setup.hpp"

    std::ofstream out(argv[3], std::ios::binary);
    auto write = [&](auto x) { out.write(reinterpret_cast<char *>(&x), sizeof x); };
    for (double v : {params.start, params.end, params.step, params.vfa_layer_height})
        write(v);
    for (auto *o : m.objects) {
        for (auto t : {o->instances.front()->get_matrix(), o->volumes.front()->get_matrix()})
            for (int i = 0; i < 3; i++)
                for (int j = 0; j < 4; j++)
                    write(t(i, j));
        auto &mesh = o->volumes.front()->mesh().its;
        write(uint32_t(mesh.vertices.size()));
        for (auto &v : mesh.vertices)
            out.write((const char *)v.data(), 12);
        write(uint32_t(mesh.indices.size()));
        for (auto &f : mesh.indices)
            out.write((const char *)f.data(), 12);
        out << o->name << "\n";
        auto dump = [&](auto &config, auto keys) {
            std::sort(keys.begin(), keys.end());
            for (auto &k : keys)
                out << k << "=" << exact(config.option(k)) << "\n";
        };
        dump(c, c.diff(before));
        dump(o->config.get(), o->config.get().keys());
    }
    if (m.plates_custom_gcodes.count(0))
        for (const auto &item : m.plates_custom_gcodes[0].gcodes) {
            write(item.print_z);
            out << item.extra;
        }
    out.close();
    Print print;
    print.apply(m, c);
    if (params.mode != CalibMode::Calib_Flow_Rate && !(belt_temp && params.test_model))
        print.set_calib_params(params);
    print.set_status_silent();
    auto error = print.validate();
    if (!error.string.empty()) {
        std::ofstream(std::string(argv[4]) + ".validation") << error.string;
        return 2;
    }
    print.process();
    GCodeProcessorResult result;
    print.export_gcode(argv[4], &result, nullptr);
}
