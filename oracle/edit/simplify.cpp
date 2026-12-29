#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/QuadricEdgeCollapse.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
void bits(float x){
    uint32_t u;
    std::memcpy(&u,&x,sizeof(x));
    std::cout<<std::hex<<u<<std::dec<<' ';
}
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    double x,y,z;
    int n,target;
    float error;
    std::string path;
    while(std::cin>>x>>y>>z>>n>>target>>error>>path){
        TriangleMesh mesh;
        if(path!="-"){
            if(!mesh.ReadSTLFile(path.c_str())){std::cout<<"load-error\n";continue;}
        }else if(n)mesh=TriangleMesh(its_make_cylinder(x,y,2*M_PI/n));
        else mesh=TriangleMesh(its_make_cube(x,y,z));
        auto &m=mesh.its;
        its_quadric_edge_collapse(m,target,&error);
        bits(error);
        std::cout<<m.vertices.size()<<' '<<m.indices.size()<<' ';
        for(auto &p:m.vertices)for(float a:p)bits(a);
        for(auto &f:m.indices)for(int a:f)std::cout<<a<<' ';
        std::cout<<"end\n";
    }
}
