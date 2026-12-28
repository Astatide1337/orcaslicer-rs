#include "libslic3r/AABBMesh.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
void scalar(double x){uint64_t b; std::memcpy(&b,&x,8);std::cout<<b<<' ';}
void point(const Vec3d &p){for(int i=0;i<3;++i)scalar(p[i]);}
void hit(const AABBMesh::hit_result &h){
    std::cout<<h.face()<<' ';
    if(h.is_hit()){scalar(h.distance());point(h.normal());point(h.position());std::cout<<h.is_inside()<<' ';}
}
int main(){
    int n,m,eps;
    while(std::cin>>n>>m>>eps){
        indexed_triangle_set mesh;
        mesh.vertices.resize(n);mesh.indices.resize(m);
        for(auto& p:mesh.vertices) std::cin>>p.x()>>p.y()>>p.z();
        for(auto& f:mesh.indices) std::cin>>f.x()>>f.y()>>f.z();
        Vec3d p,d,c;
        std::cin>>p.x()>>p.y()>>p.z()>>d.x()>>d.y()>>d.z();
        AABBMesh tree(mesh,eps);
        int i;
        scalar(tree.squared_distance(p,i,c)); std::cout<<i<<' ';point(c);
        hit(tree.query_ray_hit(p,d));
        for(const auto& h:tree.query_ray_hits(p,d))hit(h);
        std::cout<<"end\n";
    }
}
