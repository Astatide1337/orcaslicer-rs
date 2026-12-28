#include "TriangleMeshSlicer.hpp"
#include "TriangleMesh.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
double SCALING_FACTOR = SCALING_FACTOR_INTERNAL;
int main(int argc,char**){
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
        MeshSlicingParams params;
        params.mode=MeshSlicingParams::SlicingMode(mode%4);
        if(mode>=4){params.trafo.matrix().row(0) << 0.7,-0.2,0.3,0.4; params.trafo.matrix().row(1) << 0.13,1.1,-0.7,0.8; params.slicing_mode_normal_below_layer=3;}
        std::vector<Polygons> layers;
        if(argc>1){
            std::vector<Polygons> bottom;
            std::vector<std::pair<Vec3f,Vec3f>> vertical;
            slice_mesh_slabs(mesh,zs,params.trafo,&layers,&bottom,&vertical,[]{});
            for(auto &[p,n]:vertical) for(auto v:{p,n}) for(int i=0;i<3;i++){
                uint32_t b; std::memcpy(&b,&v[i],4); std::cout<<std::hex<<b<<std::dec<<' ';
            }
            layers.insert(layers.end(),bottom.begin(),bottom.end());
        }else layers=slice_mesh(mesh,zs,params);
        for(auto &layer:layers){
            std::cout<<layer.size()<<' ';
            for(auto &p:layer){
                std::cout<<p.points.size()<<' ';
                for(auto &v:p.points)std::cout<<v.x()<<' '<<v.y()<<' ';
            }
        }
        std::cout<<"end\n";
    }
}
