#include "I18N.hpp"
Slic3r::I18N::translate_fn_type Slic3r::I18N::translate_fn = nullptr;
#include "TriangleMesh.hpp"
#include "Format/OBJ.hpp"
#include <boost/log/core.hpp>
#include <cstring>
#include <iostream>
using namespace Slic3r;
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    std::string path;
    while(std::getline(std::cin,path)){
        TriangleMesh mesh;
        ObjInfo info;
        ObjParser::MtlData materials;
        std::string message;
        if(!load_obj(path.c_str(), &mesh, info, message, &materials)){std::cout<<"error\n";continue;}
        auto bits=[](float x){uint32_t b;std::memcpy(&b,&x,4);std::cout<<std::hex<<b<<std::dec<<' ';};
        for(auto &v:mesh.its.vertices) for(int i=0;i<3;i++)bits(v[i]);
        for(auto &f:mesh.its.indices) for(int i=0;i<3;i++)std::cout<<f[i]<<' ';
        for(auto &v:info.vertex_colors)for(int i=0;i<4;i++)bits(v[i]);
        for(auto &v:info.face_colors)for(int i=0;i<4;i++)bits(v[i]);
        for(auto &u:info.uvs)for(auto &v:u){bits(v.x());bits(v.y());}
        std::cout<<info.is_single_mtl<<' '<<info.lost_material_name<<' ';
        for(auto &m:info.usemtls)std::cout<<m.name<<' '<<m.face_start<<' '<<m.face_end<<' '<<m.vertexIdxFirst<<' '<<m.vertexIdxEnd<<' ';
        for(auto &name:materials.mtl_orders){
            auto &m=*materials.new_mtl_unmap.at(name);
            std::cout<<name<<' '<<m.map_Kd<<' ';
            for(auto a:{m.Ka,m.Kd,m.Ke,m.Ks,m.Tf})for(float x:a)bits(x);
            for(float x:{m.Ns,m.Ni,m.d,m.illum,m.Tr})bits(x);
        }
        for(auto &kv:std::map<int,std::string>(info.uv_map_pngs.begin(),info.uv_map_pngs.end()))std::cout<<kv.first<<' '<<kv.second<<' ';
        std::cout<<"end\n";
    }
}
