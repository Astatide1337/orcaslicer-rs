#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/CutUtils.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
template<class T> void bits(T x) {
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof(x));
    std::cout << std::hex << u << std::dec << ' ';
}
void matrix(const Transform3d& t) {
    for(int i=0;i<3;i++) for(int j=0;j<4;j++) bits(t(i,j));
}
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    double x,y,z,h,angle;
    std::string path; int flags,grooves,connector; float depth,width,flap,taper;
    while(std::cin>>x>>y>>z>>h>>angle>>flags>>grooves>>depth>>width>>flap>>taper>>connector>>path){
        Model model;
        auto *obj=model.add_object();
        obj->add_instance();
        TriangleMesh mesh;
        if(path=="-") mesh=TriangleMesh(its_make_cube(x,y,z));
        else if(!mesh.ReadSTLFile(path.c_str())) { std::cout<<"load-error\n"; continue; }
        auto *v=obj->add_volume(std::move(mesh));
        v->name="block";
        if(flags&512) v->mmu_segmentation_facets.set_triangle_from_string(4,"841");
        if(flags&1024) v->set_material_id("PLA");
        ModelObjectCutAttributes attrs;
        for(int i=0;i<10;i++) if(flags & (1<<i)) attrs = attrs | ModelObjectCutAttribute(i);
        Transform3d plane=Geometry::translation_transform(Vec3d(0,0,h))*Geometry::rotation_transform(Vec3d(angle,0,0));
        if(connector>=0){
            auto *c=obj->add_volume(TriangleMesh(its_make_cube(1,1,1)));
            c->name="joint";
            c->set_type(ModelVolumeType::NEGATIVE_VOLUME);
            c->cut_info=ModelVolume::CutInfo(CutConnectorType(connector),0.15f,0.1f);
            c->set_scaling_factor(Vec3d(2,2,4));
            c->set_offset(Vec3d(x/2,y/2,h));
        }
        Cut cut(obj,0,plane,attrs);
        Cut::Groove g; g.depth=depth; g.width=width; g.flaps_angle=flap; g.angle=taper;
        auto rot=Geometry::rotation_transform(Vec3d(angle,0,0));
        Cut split(obj,0,plane);
        std::unique_ptr<Cut> contour;
        std::vector<Cut::Part> parts;
        if(flags&2048){
            auto *tmp=split.perform_with_plane().front();
            for(auto *part:tmp->volumes) parts.push_back({!part->is_from_upper(),false});
            contour=std::make_unique<Cut>(tmp,0,plane,attrs);
        }
        const auto &objects=contour ? contour->perform_by_contour(obj,parts,0) : grooves ? cut.perform_with_groove(g,rot,grooves,2.f,30.f,flags & 4) : cut.perform_with_plane();
        for(auto *out:objects){
            std::cout<<"object ";
            matrix(out->instances.front()->get_matrix());
            for(auto *vol:out->volumes){
                std::cout<<vol->name<<' '<<int(vol->type())<<' '<<vol->cut_info.is_from_upper<<' ';
                matrix(vol->get_matrix());
                const auto &m=vol->mesh().its;
                std::cout<<m.vertices.size()<<' '<<m.indices.size()<<' ';
                for(auto &p:m.vertices)for(float a:p)bits(a);
                for(auto &f:m.indices)for(int a:f)std::cout<<a<<' ';
                if(flags&512) for(size_t j=0;j<m.indices.size();j++) std::cout<<vol->mmu_segmentation_facets.get_triangle_as_string(j)<<"/";
            }
        }
        std::cout<<"end\n";
    }
}
