#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/MeshRepair.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include <boost/log/core.hpp>
#include <cstring>
#include <iostream>
using namespace Slic3r;
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    double x,y,z;
    int mode,face;
    while(std::cin>>x>>y>>z>>mode>>face){
        auto m=its_make_cube(x,y,z);
        auto &f=m.indices[face];
        if(mode==1)m.indices.push_back(f);
        if(mode==2)m.indices.emplace_back(0,0,1);
        if(mode==3)std::swap(f[0],f[1]);
        if(mode==4)for(auto &t:m.indices)std::swap(t[0],t[1]);
        if(mode==5)m.indices.erase(m.indices.begin()+face);
        if(mode==6){m.vertices.push_back(m.vertices[f[0]]);f[0]=m.vertices.size()-1;}
        TriangleMesh mesh(std::move(m));
        MeshRepairStats stats;
        bool ok=repair_mesh(mesh,&stats);
        std::cout<<ok<<' '<<stats.modified<<' '<<stats.removed_triangles<<' '<<stats.reversed_shells<<' '<<stats.filled_holes<<' ';
        for(auto &p:mesh.its.vertices)for(float a:p){
            uint32_t u;std::memcpy(&u,&a,4);std::cout<<std::hex<<u<<std::dec<<' ';
        }
        for(auto &t:mesh.its.indices)for(int i:t)std::cout<<i;
        std::cout<<'\n';
    }
}
