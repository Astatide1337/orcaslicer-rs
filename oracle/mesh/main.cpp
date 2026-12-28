#include "TriangleMesh.hpp"
#include <cstring>
#include <iostream>
#include <oneapi/tbb/global_control.h>
using namespace Slic3r;
double SCALING_FACTOR=SCALING_FACTOR_INTERNAL;

void emit(float v) {
    uint32_t bits;
    std::memcpy(&bits,&v,4);
    std::cout << std::hex << bits << std::dec << ' ';
}
void emit(const Vec3f &v){ for(int i=0;i<3;i++) emit(v[i]); }
void emit(const Vec3i32 &v){ for(int i=0;i<3;i++) std::cout << v[i] << ' '; }
void dump(const indexed_triangle_set &mesh){
    std::cout << mesh.vertices.size() << ' ' << mesh.indices.size() << ' ';
    for(auto &p:mesh.vertices) emit(p);
    for(auto &f:mesh.indices) emit(f);
}
void stats(const TriangleMesh &mesh) {
    auto &s=mesh.stats();
    emit(s.min);emit(s.max);emit(s.size);emit(s.volume);
    std::cout << s.number_of_facets << ' ' << s.number_of_parts << ' ' << s.open_edges << ' ';
}
int main(){
    // MeshSplitImpl.hpp assigns both faces from each worker. Select one worker
    // so overlapping writes on non-manifold edges cannot race.
    tbb::global_control workers(tbb::global_control::max_allowed_parallelism,1);
    size_t n,m;
    while(std::cin >> n >> m){
        indexed_triangle_set mesh;
        mesh.vertices.resize(n);mesh.indices.resize(m);
        for(auto &v:mesh.vertices) for(int i=0;i<3;++i){
            uint32_t bits; std::cin >> std::hex >> bits >> std::dec;
            std::memcpy(&v[i],&bits,4);
        }
        for(auto &f:mesh.indices) std::cin >> f[0] >> f[1] >> f[2];
        emit(its_volume(mesh));
        emit(its_average_edge_length(mesh));
        for(auto v:its_face_normals(mesh)) emit(v);
        std::cout << its_merge_vertices(mesh,false) << ' ';
        std::cout << its_remove_degenerate_faces(mesh,false) << ' ';
        std::cout << its_compactify_vertices(mesh,false) << ' ';
        dump(mesh);
        for(auto v:its_face_neighbors(mesh)) emit(v);
        auto parts=its_split(mesh);
        std::cout << parts.size() << ' ';
        for(auto &part:parts) dump(part);
        TriangleMesh object(mesh);stats(object);
        object.scale(Vec3f(1.25f,2.75f,0.75f));
        object.translate(Vec3f(3.f,-5.f,7.f));
        object.rotate(0.315f,Z);
        Transform3d t=Transform3d::Identity();
        t.linear() << -1.3,0.4,0.1,0.2,0.83,0.11,0.33,0.03,1.7;
        t.translation()=Vec3d(0.31,-0.37,0.2);
        object.transform(t,true);
        stats(object);dump(object.its);
        Transform3f tf=t.cast<float>();
        for(auto hull:{object.convex_hull(),its_convex_hull_2d_above(object.its,tf,0.25f)}){
            std::cout<<hull.points.size()<<' ';
            for(auto p:hull.points) std::cout<<p.x()<<' '<<p.y()<<' ';
        }
        std::cout << "end\n";
    }
}
