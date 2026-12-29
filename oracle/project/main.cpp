// OrcaSlicer v2.5.5, AGPL-3.0. Read newline-separated paths on stdin.
#include <iostream>
#include <iomanip>
#include <tbb/parallel_for.h>
#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "Model.hpp"
#include "Utils.hpp"
#include "Format/bbs_3mf.hpp"
#include "Format/3mf.hpp"
#include "Format/AMF.hpp"
#include "Format/OBJ.hpp"
#include "Format/STL.hpp"
using namespace Slic3r;
#ifdef FORMATS
#include "paint.hpp"
#include "Format/DRC.hpp"
#include "Format/ZipperArchiveImport.hpp"
#include "Format/svg.hpp"
#endif
static void matrix(const Transform3d &m) {
    for (int i = 0; i < 3; i++)
        for (int j = 0; j < 4; j++) {
            uint64_t u;
            double d = m(i, j);
            memcpy(&u, &d, 8);
            printf(" %016lx", u);
        }
    puts("");
}
static uint32_t single(float x) {
    uint32_t u;
    memcpy(&u, &x, 4);
    return u;
}
static uint64_t bits(double d) {
    uint64_t u;
    memcpy(&u, &d, 8);
    return u;
}
template <class C> void config(const C &c) {
    for (auto &key : c.keys()) {
        auto value = c.opt_serialize(key);
        printf("@c %s ", key.c_str());
        for (unsigned char b : value)
            printf("%02x", b);
        puts("");
    }
}
int main(int argc, char **argv) {
    set_temporary_dir(getenv("TMPDIR") ? getenv("TMPDIR") : "/tmp");
    std::string path;
    while (std::getline(std::cin, path))
        try {
            Model m;
            DynamicPrintConfig c;
            ConfigSubstitutionContext ctx(ForwardCompatibilitySubstitutionRule::Enable);
            PlateDataPtrs plates;
            std::vector<Preset *> presets;
            Semver ver;
            bool b = false, o = false;
            ObjInfo info;
            std::string msg, mode = argv[1];
#ifdef FORMATS
            if (mode == "zipper") {
                auto archive = read_zipper_archive(path, {".ini", ".png"}, {"preview"});
                auto profile = extract_profile(archive, c);
                for (auto &entry : archive.entries) {
                    printf("@entry %s ", entry.fname.c_str());
                    for (auto byte : entry.buf) printf("%02x", byte);
                    puts("");
                }
                puts("@model 0");
                config(profile.first);
                continue;
            }
#endif
            bool ok =
#ifdef FORMATS
                      mode == "paint" ? load_obj(path.c_str(), &m, info, msg) && paint(m, info)
                    : mode == "drc" ? load_drc(path.c_str(), &m)
                    : mode == "step-coarse" ? (m = Model::read_from_step(path, LoadStrategy::LoadModel, nullptr, nullptr, nullptr, 0.05, 0.3, false), true)
                    : mode == "step-split" ? (m = Model::read_from_step(path, LoadStrategy::LoadModel, nullptr, nullptr, nullptr, 0.003, 0.5, true), true)
                    : mode == "step" ? (m = Model::read_from_step(path, LoadStrategy::LoadModel, nullptr, nullptr, nullptr, 0.003, 0.5, false), true)
                    : mode == "scene" ? scene_samples(path,m,false)
                    : mode == "scene-paint" ? scene_samples(path,m,true)
                    : mode == "assimp" ? (m = Model::read_from_file(path, nullptr, nullptr, LoadStrategy::LoadModel), true)
                    : mode == "svg" ? load_svg(path.c_str(), &m, msg)
                    : mode == "texture" ? texture(path, m, info, msg)
                    :
#endif
                      mode == "obj"   ? load_obj(path.c_str(), &m, info, msg)
                      : mode == "stl" ? load_stl(path.c_str(), &m)
                      : mode == "amf" ? load_amf(path.c_str(), &c, &ctx, &m, &b)
                      : std::string(argv[1]) == "prusa"
                          ? load_3mf(path.c_str(), c, ctx, &m, true)
                          : load_bbs_3mf(path.c_str(), &c, &ctx, &m, &plates, &presets, &b, &o, &ver, nullptr,
                                         LoadStrategy::LoadModel | LoadStrategy::LoadConfig |
                                             LoadStrategy::CheckVersion | LoadStrategy::Silence);
            if (!ok)
                puts("@error");
            else {
                printf("@model %zu\n", m.objects.size());
                config(c);
                for (auto plate : plates)
                    printf("@plate %d %d %s\n", plate->plate_index, plate->locked, plate->plate_name.c_str());
                for (auto &it : m.plates_custom_gcodes) {
                    printf("@codes %d %d\n", int(it.first), int(it.second.mode));
                    for (auto &g : it.second.gcodes) {
                        printf("@code %016lx %d %d %s ", bits(g.print_z), int(g.type), g.extruder, g.color.c_str());
                        for (unsigned char b : g.extra)
                            printf("%02x", b);
                        puts("");
                    }
                }
                for (auto obj : m.objects) {
                    printf("@object %zu %zu %s\n", obj->instances.size(), obj->volumes.size(), obj->name.c_str());
                    config(obj->config);
                    printf("@drop %d\n", int(obj->auto_drop));
                    for (auto x : obj->layer_height_profile.get())
                        printf("@h %016lx\n", bits(x));
                    for (auto &r : obj->layer_config_ranges) {
                        printf("@range %016lx %016lx\n", bits(r.first.first), bits(r.first.second));
                        config(r.second);
                    }
                    for (auto &p : obj->brim_points)
                        printf("@brim %08x %08x %08x %08x\n", single(p.pos[0]), single(p.pos[1]), single(p.pos[2]),
                               single(p.head_front_radius));
                    if (obj->is_cut())
                        printf("@cut %zu %zu %zu\n", size_t(obj->cut_id.id().id), size_t(obj->cut_id.check_sum()),
                               size_t(obj->cut_id.connectors_cnt()));
                    for (auto i : obj->instances) {
                        printf("@i %d", int(i->printable));
                        matrix(i->get_matrix());
                        if (i->is_assemble_initialized()) {
                            auto d = i->get_offset_to_assembly();
                            printf("@assembly %016lx %016lx %016lx", bits(d[0]), bits(d[1]), bits(d[2]));
                            matrix(i->get_assemble_transformation().get_matrix());
                        }
                    }
                    for (auto v : obj->volumes) {
                        printf("@volume %d %s\n", int(v->type()), v->name.c_str());
                        printf("@t");
                        matrix(v->get_matrix());
                        config(v->config);
                        auto &s = v->source;
                        printf("@src %d %d %016lx %016lx %016lx %d %d %s\n", s.object_idx, s.volume_idx,
                               bits(s.mesh_offset[0]), bits(s.mesh_offset[1]), bits(s.mesh_offset[2]),
                               s.is_converted_from_inches, s.is_converted_from_meters, s.input_file.c_str());
                        printf("@matrix");
                        matrix(s.transform.get_matrix());
                        if (v->is_cut_connector())
                            printf("@connector %d %08x %08x\n", int(v->cut_info.connector_type),
                                   single(v->cut_info.radius_tolerance), single(v->cut_info.height_tolerance));
                        auto &its = v->mesh().its;
                        for (int j = 0; j < int(its.indices.size()); j++) {
                            if (j < its.properties.size() && int(its.properties[j].type) != 0)
                                printf("@property %d %d %016lx\n", j, int(its.properties[j].type),
                                       bits(its.properties[j].area));
                            int k = 0;
                            for (auto a : {&v->supported_facets, &v->seam_facets, &v->mmu_segmentation_facets,
                                           &v->fuzzy_skin_facets}) {
                                auto x = a->get_triangle_as_string(j);
                                if (!x.empty())
                                    printf("@paint %d %d %s\n", j, k, x.c_str());
                                ++k;
                            }
                            for (int slot = 0; slot < 8; slot++) {
                                auto x = v->texture_displacement_facet(slot).get_triangle_as_string(j);
                                if (!x.empty())
                                    printf("@paint %d %d %s\n", j, slot + 4, x.c_str());
                            }
                        }
                        for (auto &p : its.vertices) {
                            uint32_t u[3];
                            memcpy(u, p.data(), 12);
                            printf("@v %08x %08x %08x\n", u[0], u[1], u[2]);
                        }
                        for (auto &f : its.indices)
                            printf("@f %d %d %d\n", f[0], f[1], f[2]);
                    }
                }
#ifdef FORMATS
                if (argc > 3 && std::string(argv[3]) == "prusa") {
                    m.add_default_instances();
                    if (!store_3mf(argv[2], &m, nullptr, false)) puts("@store-error");
                } else if (argc > 5 && std::string(argv[3]) == "drc") {
                    auto mesh = m.objects.front()->volumes.front()->mesh();
                    if (!store_drc(argv[2], &mesh, atoi(argv[4]), atoi(argv[5]))) puts("@store-error");
                } else
#endif
                if (argc > 2 && (mode == "obj" || mode == "stl")) {
                    auto mesh = m.objects.front()->volumes.front()->mesh();
                    store_obj((std::string(argv[2]) + ".obj").c_str(), &mesh);
                    store_stl((std::string(argv[2]) + ".stl").c_str(), &mesh, true);
                    store_stl((std::string(argv[2]) + ".ascii.stl").c_str(), &mesh, false);
                } else if (argc > 2) {
                    StoreParams s;
                    s.path = argv[2];
                    if (s.path.back() == '/')
                        s.path += path.substr(path.find_last_of('/') + 1);
                    s.model = &m;
                    s.config = &c;
                    s.plate_data_list = plates;
                    s.project_presets = presets;
                    if (argc > 3)
                        s.strategy = SaveStrategy(atoi(argv[3]));
                    if (!store_bbs_3mf(s))
                        puts("@store-error");
                }
            }
            release_PlateData_list(plates);
            for (auto p : presets)
                delete p;
        } catch (...) {
            puts("@error");
        }
}
