// Slices with the original engine and the settings of a G-code file, without the placement step of the program:
//   main <settings.gcode> <model.obj> <out.gcode|-> [paths.txt]
// The second output has all toolpaths, as `export_replay` writes them.
#include <sstream>
#include <iostream>
#include <fstream>
#include <map>
#include <set>
#include <queue>
#include <thread>
#include <mutex>
#include <functional>
#include <boost/format.hpp>
#include <tbb/concurrent_unordered_map.h>
#include <tbb/parallel_for.h>
#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#define private public
#define protected public
#include "Model.hpp"
#include "Print.hpp"
#include "Layer.hpp"
#include "ExtrusionEntityCollection.hpp"
#include "GCode.hpp"
#undef private
#undef protected
using namespace Slic3r;
static std::FILE *out;
static std::string number(double v) { char text[32]; snprintf(text, 32, "%.6f", v); return text; }
// One line for each path: where it is, its nesting, role, width, height and volume as they are stored, and its points.
static void show(const std::string &at, const ExtrusionEntity *e) {
    if (auto *c = dynamic_cast<const ExtrusionEntityCollection *>(e)) {
        fprintf(out, "%s collection %d\n", at.c_str(), int(c->no_sort));
        for (auto *x : c->entities) show(at + " .", x);
    } else if (auto *m = dynamic_cast<const ExtrusionMultiPath *>(e)) {
        for (auto &p : m->paths) show(at + " multi", &p);
    } else if (auto *l = dynamic_cast<const ExtrusionLoop *>(e)) {
        for (auto &p : l->paths) show(at + " loop", &p);
    } else if (auto *p = dynamic_cast<const ExtrusionPath *>(e)) {
        uint32_t w, h; uint64_t v; memcpy(&w, &p->width, 4); memcpy(&h, &p->height, 4); memcpy(&v, &p->mm3_per_mm, 8);
        fprintf(out, "%s %d %08x %08x %016lx", at.c_str(), int(p->role()), w, h, v);
        for (auto &q : p->polyline.points) fprintf(out, " %ld,%ld,%ld", long(q.x()), long(q.y()), long(q.z()));
        fputs("\n", out);
    }
}
int main(int argc, char **argv) {
    DynamicPrintConfig config = DynamicPrintConfig::full_print_config();
    {
        DynamicPrintConfig own; own.load_from_gcode_file(argv[1], ForwardCompatibilitySubstitutionRule::Disable);
        config.apply(own, true);
    }
    Model model = Model::read_from_file(argv[2], nullptr, nullptr, LoadStrategy::LoadModel | LoadStrategy::AddDefaultInstances);
    for (auto &o : model.objects) o->ensure_on_bed();
    Print print;
    print.apply(model, config);
    print.set_status_silent();
    auto e = print.validate();
    if (!e.string.empty()) std::cerr << e.string << "\n";
    print.process();
    std::string what = argc > 4 ? argv[4] : "";
    if (argc > 4) {
        out = std::fopen(argv[4], "w");
        for (size_t o = 0; o < print.objects().size(); ++o) {
            for (auto *l : print.objects()[o]->layers()) for (size_t r = 0; r < l->regions().size(); ++r) {
                std::string at = std::to_string(o) + " layer " + number(l->print_z) + " region " + std::to_string(r);
                show(at + " walls", &l->regions()[r]->perimeters);
                show(at + " fills", &l->regions()[r]->fills);
            }
            for (auto *l : print.objects()[o]->support_layers())
                show(std::to_string(o) + " support " + number(l->print_z), &l->support_fills);
        }
        for (auto &g : print.skirt_brim_groups()) {
            show("skirt", &g.skirt);
            for (auto &b : g.brims) show("brim", &b.brim);
        }
        std::fclose(out);
    }
    if (std::string(argv[3]) != "-") { GCodeProcessorResult r; print.export_gcode(argv[3], &r, nullptr); }
}
