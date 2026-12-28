#include "TriangleMesh.hpp"
#include <boost/log/core.hpp>
#include <cstring>
#include <fstream>
#include <iostream>
using namespace Slic3r;
int main(int argc,char**argv){
    boost::log::core::get()->set_logging_enabled(false);
    std::string path;
    int n=0;
    while(std::getline(std::cin,path)){
        TriangleMesh mesh;
        if(!mesh.ReadSTLFile(path.c_str(),true)){ std::cout<<"error\n";continue; }
        auto name=std::string(argv[1])+"/"+std::to_string(n++);
        if(!mesh.write_ascii((name+".ascii").c_str())||!mesh.write_binary((name+".bin").c_str()))return 1;
        auto bits=[](float x){uint32_t b;std::memcpy(&b,&x,4);std::cout<<std::hex<<b<<std::dec<<' ';};
        auto &s=mesh.stats();
        std::cout<<s.number_of_parts<<' '<<s.open_edges<<' ';
        bits(s.volume);
        std::cout<<mesh.its.vertices.size()<<' '<<mesh.its.indices.size()<<' ';
        for(auto &v:mesh.its.vertices) for(int i=0;i<3;i++)bits(v[i]);
        for(auto &f:mesh.its.indices) for(int i=0;i<3;i++)std::cout<<f[i]<<' ';
        std::cout<<"end\n";
    }
}
