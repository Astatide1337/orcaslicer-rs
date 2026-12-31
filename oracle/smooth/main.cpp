// Subdivides each STL file named with TriangleMeshDeal::smooth_triangle_mesh and prints the bits of the vertices and
// the triangles, as crates/edit/examples/smooth_replay.rs.
#include "libslic3r/TriangleMesh.hpp"
#include "libslic3r/TriangleMeshDeal.hpp"
#include <cstdint>
#include <cstdio>
#include <cstring>

int main(int argc, char** argv)
{
    for (int i = 1; i < argc; ++i) {
        Slic3r::TriangleMesh mesh;
        if (!mesh.ReadSTLFile(argv[i])) return 1;
        bool ok;
        const auto out = Slic3r::TriangleMeshDeal::smooth_triangle_mesh(mesh, ok);
        std::printf("%zu %zu\n", out.its.vertices.size(), out.its.indices.size());
        for (const auto& v : out.its.vertices) {
            std::uint32_t bits[3];
            std::memcpy(bits, v.data(), sizeof(bits));
            std::printf("%08x %08x %08x\n", bits[0], bits[1], bits[2]);
        }
        for (const auto& f : out.its.indices)
            std::printf("%d %d %d\n", f[0], f[1], f[2]);
    }
}
