#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/Model.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    double x,y,z;
    int reuse;
    Vec3d d;
    while(std::cin>>x>>y>>z>>reuse>>d.x()>>d.y()>>d.z()){
        Model model;
        auto *v=model.add_object()->add_volume(TriangleMesh(its_make_cube(x,y,z)));
        auto &paint=v->mmu_segmentation_facets;
        for(int i=0;i<12;++i){
            std::string text;std::cin>>text;
            if(text!="-")paint.set_triangle_from_string(i,text);
        }
        std::optional<std::reference_wrapper<const TriangleSelector::TriangleSplittingData>> previous;
        if(reuse)previous=std::cref(paint.get_data());
        auto &mesh=v->mesh().its;
        paint.set_data(TriangleSelector::remap_painting(mesh,paint.get_data(),mesh,Geometry::translation_transform(d),previous));
        for(int i=0;i<12;++i)std::cout<<paint.get_triangle_as_string(i)<<'/';
        std::cout<<"end\n";
    }
}
