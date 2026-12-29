// OrcaSlicer.cpp convert_obj_cluster_colors for one model per fresh palette.
#include "ObjColorUtils.hpp"
static bool paint(Model &m, ObjInfo &info) {
    bool vertex = !info.vertex_colors.empty();
    auto &input = vertex ? info.vertex_colors : info.face_colors;
    if (!info.lost_material_name.empty() || (!info.face_colors.empty() &&
        info.face_colors.size() < m.objects.at(0)->volumes.at(0)->mesh().facets_count())) return false;
    if (input.empty() || (!vertex && info.has_uv_png)) return true;
    std::vector<RGBA> centers;
    std::vector<int> labels;
    char count = -1;
    obj_color_deal_algo(input, centers, labels, count, 32);
    std::vector<unsigned char> ids;
    for (auto label : labels) ids.push_back(label + 1);
    for (auto color : centers)
        printf("@colour %02X%02X%02X\n", int(color[0]*255), int(color[1]*255), int(color[2]*255));
    return vertex ? Model::obj_import_vertex_color_deal(ids, ids.at(0), &m)
                  : Model::obj_import_face_color_deal(ids, ids.at(0), &m);
}

#include "TexturePainting.hpp"
static bool texture(const std::string &path, Model &m, ObjInfo &info, std::string &msg) {
    ObjParser::MtlData materials;
    if (!load_obj(path.c_str(), &m, info, msg, nullptr, &materials)) return false;
    TexturedMesh mesh;
    if (!obj_to_textured_mesh(info, m.objects.at(0)->volumes.at(0)->mesh().its, materials,
                              path.substr(0, path.find_last_of('/')), mesh)) return false;
    std::vector<std::array<size_t,3>> colors;
    if (!sample_original_face_colors(mesh, colors)) return false;
    for (auto c : colors) printf("@sample %zu %zu %zu\n", c[0], c[1], c[2]);
    return true;
}

static bool scene_samples(const std::string& path, Model &m, bool apply) {
    m = Model::read_from_file(path, nullptr, nullptr, LoadStrategy::LoadModel);
    std::vector<std::array<size_t,3>> colors;
    if (!m.texture_mesh || !sample_original_face_colors(*m.texture_mesh, colors)) return false;
    if (apply) {
        ObjInfo info;
        for (auto c : colors)
            info.face_colors.push_back({float(c[0])/255.f,float(c[1])/255.f,float(c[2])/255.f,1.f});
        return paint(m,info);
    }
    for (auto c : colors) printf("@sample %zu %zu %zu\n", c[0], c[1], c[2]);
    return true;
}
