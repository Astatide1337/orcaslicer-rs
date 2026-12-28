#include "libslic3r/AABBMesh.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include "libslic3r/AABBTreeLines.hpp"
#include "libslic3r/KDTreeIndirect.hpp"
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
        auto coord=[&](size_t i,size_t j){return double(mesh.vertices[i][j]);};
        KDTreeIndirect<3,double,decltype(coord)> kd(coord,n);
        auto emit=[](size_t i){std::cout<<i<<' ';};
        auto even=[](size_t i){return i%2==0;};
        visit_nearby_points(kd,p,10.,emit);std::cout<<"| ";
        for(auto id:find_nearby_points(kd,p,10.,even))emit(id);
        std::cout<<"| ";
        for(auto id:find_nearby_points(kd,Vec3d(p.array()-6.),Vec3d(p.array()+6.),even))emit(id);
        std::cout<<"| ";
        std::vector<Linef> lines;
        for(int i=0;i<n;++i)lines.emplace_back(mesh.vertices[i].head<2>().cast<double>(),mesh.vertices[(i+1)%n].head<2>().cast<double>());
        AABBTreeLines::LinesDistancer<Linef> dist(lines);
        auto [len,idx,q]=dist.distance_from_lines_extra<true>(p.head<2>());
        scalar(len);emit(idx);scalar(q.x());scalar(q.y());
        for(auto [v,j]:dist.intersections_with_line<true>(Linef(p.head<2>(),Vec2d(11.,11.)))){emit(j);scalar(v.x());scalar(v.y());}
        std::cout<<"| ";
        auto aabb=AABBTreeIndirect::build_aabb_tree_over_indexed_triangle_set(mesh.vertices,mesh.indices);
        double limit=5.;std::cout<<AABBTreeIndirect::is_any_triangle_in_radius(mesh.vertices,mesh.indices,aabb,p,limit)<<' ';
        std::cout<<"end\n";
    }
}
