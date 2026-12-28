#include "libslic3r/TriangleMeshSlicer.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include "libslic3r/ExPolygon.hpp"
#include "libslic3r/ClipperUtils.hpp"
#include <boost/log/core.hpp>
#include <chrono>
#include <iostream>
using namespace Slic3r;
int main(int argc, char **) {
    boost::log::core::get()->set_logging_enabled(false);
    size_t n, m, k, mode;
    while (std::cin >> n >> m >> k >> mode) {
        indexed_triangle_set mesh;
        mesh.vertices.resize(n);
        mesh.indices.resize(m);
        for (auto &v : mesh.vertices) std::cin >> v.x() >> v.y() >> v.z();
        for (auto &f : mesh.indices) std::cin >> f.x() >> f.y() >> f.z();
        std::vector<float> zs(k);
        for (float &z : zs) std::cin >> z;
        MeshSlicingParamsEx params;
        params.mode = MeshSlicingParams::SlicingMode(mode % 4);
        if (mode >= 4) {
            params.trafo.matrix().row(0) << 0.7,-0.2,0.3,0.4;
            params.trafo.matrix().row(1) << 0.13,1.1,-0.7,0.8;
            params.slicing_mode_normal_below_layer = 3;
        }
        std::cin >> params.closing_radius >> params.extra_offset >> params.resolution;
        auto start = std::chrono::steady_clock::now();
        std::vector<ExPolygons> layers;
        if (argc == 1) {
            layers = slice_mesh_ex(mesh, zs, params);
        } else {
            auto projected = project_mesh(mesh, params.trafo, []{});
            layers.push_back(union_ex(projected));
            layers.push_back(TriangleMesh(mesh).horizontal_projection());
        }
        if (std::getenv("BENCH"))
            std::cerr << std::chrono::duration<double>(std::chrono::steady_clock::now()-start).count() << '\n';
        for (auto &layer : layers) {
            std::cout << layer.size() << ' ';
            for (auto &ex : layer) {
                auto print = [](const Polygon &p) {
                    std::cout << p.points.size() << ' ';
                    for (auto &v : p.points) std::cout << v.x() << ' ' << v.y() << ' ';
                };
                std::cout << 1+ex.holes.size() << ' ';
                print(ex.contour);
                for (auto &hole : ex.holes) print(hole);
            }
        }
        std::cout << "end\n";
    }
}
