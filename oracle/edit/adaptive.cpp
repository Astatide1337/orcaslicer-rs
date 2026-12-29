#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/TextureDisplacement.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    float x,y,z,target,border,floor,tol,colour;
    int budget,mode;
    unsigned mask;
    while(std::cin>>x>>y>>z>>target>>border>>floor>>tol>>colour>>budget>>mask>>mode) {
        auto m=its_make_cube(x,y,z);
        if(mode&4)m.indices.pop_back();
        if(mode&8)m.indices.push_back(m.indices.front());
        std::vector<uint8_t> flags;
        for(size_t i=0;i<m.indices.size();i++)flags.push_back((mask>>(2*i))&3);
        std::vector<int> source;
        auto sample=[mode](const Vec3f& p,const Vec3f& n)->float{
            if(mode&1)return p.x()+p.y()>5.f?2.f:0.f;
            return p.x()*p.y()*0.02f+n.z()*0.125f;
        };
        auto color=[](const Vec3f& p,const Vec3f& n)->int{return p.z()+n.x()>4.f;};
        auto out=subdivide_mesh_adaptive(m,flags,target,budget,&source,sample,tol,floor,border,{},color,colour,mode&2);
        std::cout<<std::hex<<out.vertices.size()<<" "<<out.indices.size();
        for(auto &v:out.vertices)for(float a:v){uint32_t bits;std::memcpy(&bits,&a,4);std::cout<<" "<<bits;}
        for(auto &f:out.indices)for(int i:f)std::cout<<" "<<i;
        for(int i:source)std::cout<<" "<<i;
        std::cout<<"\n";
    }
}
