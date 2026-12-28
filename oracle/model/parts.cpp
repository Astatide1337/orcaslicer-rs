// Model pulls in NSVGUtils. Supply NanoSVG just as the upstream tests do.
#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/Model.hpp"
#include "libslic3r/CustomGCode.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
template<class T> void bits(T x) {
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof(x));
    std::cout << std::hex << u << std::dec << ' ';
}
static void box(const BoundingBoxf3 &b) {
    for (auto v : {b.min,b.max}) for (auto x:v) bits(x);
}
static void mesh(const TriangleMesh &m) {
    std::cout << m.its.vertices.size() << ' ' << m.its.indices.size() << ' ';
    for (auto &v:m.its.vertices) for (int i=0;i<3;++i) bits(v[i]);
    for (auto &f:m.its.indices) for (int i=0;i<3;++i) std::cout << f[i] << ' ';
}
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    int n,a,b;
    while(std::cin>>n>>a>>b){
        Model model;
        auto *obj=model.add_object();
        TriangleMesh m;
        for(int i=0;i<n;++i){
            double x,y,z;
            float px,py,pz;
            std::cin>>x>>y>>z>>px>>py>>pz;
            TriangleMesh cube(its_make_cube(x,y,z));
            cube.translate(px,py,pz);
            m.merge(cube);
        }
        auto *v=obj->add_volume(std::move(m));
        v->name="block";
        if(a>=0)obj->config.set("extruder",a);
        if(b>=0)v->config.set("extruder",b);
        auto base=v->id().id;
        if(b==6) for(int i=0;i<n;++i)v->mmu_segmentation_facets.set_triangle_from_string(i*12,"841");
        std::cout<<v->split(4,b==6)<<' ';
        for(auto *part:obj->volumes){
            std::cout<<part->name<<' '<<part->id().id-base<<' '<<part->extruder_id()<<' ';
            for(auto x:part->get_offset())bits(x);
            for(auto x:part->source.mesh_offset)bits(x);
            mesh(part->mesh());
            if(b==6)for(int j=0;j<12;++j)std::cout<<part->mmu_segmentation_facets.get_triangle_as_string(j)<<"/";
        }
        std::cout<<"end\n";
    }
}
