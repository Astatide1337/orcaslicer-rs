// Preserve Draco attribute ordering and positions for the fixed v2.5.5 resources.
#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "Model.hpp"
#include "Format/DRC.hpp"
#include <fstream>

int main(int argc, char **argv) {
    Slic3r::TriangleMesh mesh;
    if (argc != 3 || !Slic3r::load_drc(argv[1], &mesh)) return 1;
    std::ofstream out(argv[2], std::ios::binary);
    auto triples = [&](const auto &v) {
        uint32_t count = v.size();
        out.write(reinterpret_cast<const char *>(&count), 4);
        for (const auto &p : v) out.write(reinterpret_cast<const char *>(p.data()), 12);
    };
    triples(mesh.its.vertices);
    triples(mesh.its.indices);
    return !out;
}
