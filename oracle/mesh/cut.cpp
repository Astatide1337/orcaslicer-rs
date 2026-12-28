#include <boost/log/core.hpp>
#include "TriangleMeshSlicer.hpp"
#include "TriangleMesh.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
#include "Tesselate.hpp"
// No cap triangulation is allowed in the uncapped oracle. Fail if called.
std::vector<Vec3d> Slic3r::triangulate_expolygons_3d(const ExPolygons&, double, bool){std::abort();}
double SCALING_FACTOR = SCALING_FACTOR_INTERNAL;
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    size_t n,m,k;
    int mode;
    while(std::cin>>n>>m>>k>>mode){
        indexed_triangle_set mesh;
        mesh.vertices.resize(n);mesh.indices.resize(m);
        for(auto &p:mesh.vertices)std::cin>>p.x()>>p.y()>>p.z();
        for(auto &f:mesh.indices)std::cin>>f.x()>>f.y()>>f.z();
        std::vector<float> zs(k);
        for(auto &z:zs)std::cin>>z;
        for(float z:zs){
            indexed_triangle_set upper,lower;
            cut_mesh(mesh,z,&upper,&lower,false);
            for(auto part:{&upper,&lower}){
                std::cout<<part->vertices.size()<<' '<<part->indices.size()<<' ';
                for(auto &v:part->vertices)for(int i=0;i<3;i++){
                    uint32_t b; std::memcpy(&b,&v[i],4); std::cout<<std::hex<<b<<std::dec<<' ';
                }
                for(auto &f:part->indices)for(int i=0;i<3;i++)std::cout<<f[i]<<' ';
            }
        }
        std::cout<<"end\n";
    }
}
