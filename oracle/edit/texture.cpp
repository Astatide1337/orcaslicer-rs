#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/TextureDisplacement.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    float x,y,z,maxedge,depth,scale,angle,mid,strength;
    int mask,tile,blend,passes,projection;float fade;
    std::string hex,path;
    while(std::cin>>x>>y>>z>>maxedge>>depth>>scale>>angle>>mid>>mask>>tile>>blend>>strength>>passes>>projection>>fade>>hex>>path){
        bool color=projection>=10;
        if(color)projection-=10;
        TriangleMesh orig;
        if(path!="-"){
            if(!orig.ReadSTLFile(path.c_str())){std::cout<<"load-error\n";continue;}
        }else orig=TriangleMesh(its_make_cube(x,y,z));
        TriangleMesh m(subdivide_mesh_uniform(orig.its,maxedge,2));
        TextureDisplacementFacetsData data;
        std::vector<TextureDisplacementLayer> layers;
        for(int slot=0;slot<2;slot++){
            TriangleSelector selector(m);
            for(int i=0;i<int(m.its.indices.size());i++)
                if(mask&(1<<((i+slot)%12)))selector.set_facet(i,EnforcerBlockerType::ENFORCER);
            data[slot]=selector.serialize();
            TextureDisplacementLayer l;
            l.projection_method=TextureProjectionMethod(projection);l.edge_smoothing=fade>0;l.edge_smoothing_amount=fade;
            l.color_enabled=color;
            l.slot=slot;l.depth_mm=depth;l.tiling_scale=scale;l.rotation_deg=angle;l.midlevel=mid;
            l.tile_enabled=tile!=0;l.tile_method=TextureTileMethod(tile==2);l.invert=slot==1;
            l.blend_mode=TextureBlendMode(blend);
            l.image_data=std::make_shared<std::vector<unsigned char>>();
            for(size_t i=0;i<hex.size();i+=2)l.image_data->push_back(std::stoi(hex.substr(i,2),nullptr,16));
            layers.push_back(l);
        }
        TextureDisplacementOptions opt;
        opt.pipeline_v2=false;opt.displace_border=(mask&1);opt.smooth_enabled=passes>0;
        opt.smooth_iterations=passes;opt.smooth_strength=strength;
        std::vector<Vec2f> uv;
        if(projection==5)for(size_t i=0;i<3*m.its.indices.size();++i)
            uv.emplace_back(float(i%11)/10.f,float((i*3)%17)/16.f);
        TextureColorRequest request;
        std::vector<uint8_t> colors;
        request.out_triangle=&colors;
        request.min_color_region_mm2=0;
        request.quantize=[](const Vec3f& v){return int((v.x()+2*v.y()+3*v.z())*5.f);};
        auto mesh=build_texture_displacement(m.its,layers,data,opt,{},color?&request:nullptr,
            Transform3d::Identity(),nullptr,nullptr,uv.empty()?nullptr:&uv);
        std::cout<<std::hex<<mesh.vertices.size()<<" "<<mesh.indices.size();
        for(auto &v:mesh.vertices)for(float a:v){uint32_t bits;std::memcpy(&bits,&a,4);std::cout<<" "<<bits;}
        for(auto &f:mesh.indices)for(int a:f)std::cout<<" "<<a;
        if(color)for(auto c:colors)std::cout<<" "<<int(c);
        std::cout<<"\n";
    }
}
