#include "libslic3r/TriangleMesh.hpp"
#include "libslic3r/TextureDisplacement.hpp"
#include <cstring>
#include <iostream>
using namespace Slic3r;
void bits(float x) {
    uint32_t u;
    std::memcpy(&u,&x,sizeof(u));
    std::cout << " " << u;
}
int main() {
    float padding;
    TextureIsland transform;
    while (std::cin >> padding >> transform.offset.x() >> transform.offset.y() >> transform.rotation_deg >> transform.scale) {
        indexed_triangle_set mesh;
        mesh.vertices.resize(4);
        for (auto &v:mesh.vertices)
            for (int i=0;i<3;i++) std::cin >> v[i];
        mesh.indices={{0,2,1},{0,1,3},{1,2,3},{2,0,3}};
        auto u=compute_patch_unwrap(mesh,0.f,padding);
        std::vector<TextureIsland> transforms(u.chart_count,transform);
        std::cout << "@" << u.chart_count;
        for (int i=0;i<u.chart_count;i++) {
            auto m=island_transform_matrix(i,u,transforms);
            for (int j=0;j<2;j++) for (int k=0;k<3;k++) bits(m(j,k));
        }
        for (size_t i=0;i<u.uvs.size();i++) {
            bits(u.uvs[i].x()); bits(u.uvs[i].y());
            std::cout << " " << u.source_vertex[i] << " " << u.vertex_chart[i];
        }
        for (auto &t:u.indices) for (int k=0;k<3;k++) std::cout << " " << t[k];
        for (auto f:u.source_face) std::cout << " " << f;
        for (auto [a,b]:u.boundary_edges) std::cout << " " << a << " " << b;
        std::cout << "\n";
    }
}
