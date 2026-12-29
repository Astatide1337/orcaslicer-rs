#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/TriangleMesh.hpp"
#include "libslic3r/Measure.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
using namespace Slic3r::Measure;
void emit(double d){uint64_t bits; std::memcpy(&bits,&d,8); std::cout<<" "<<std::hex<<bits;}
void emit(Vec3d v){for(int i=0;i<3;i++)emit(v[i]);}
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    double x,y,z;
    std::string path;
    while(std::cin>>x>>y>>z>>path){
        TriangleMesh mesh;
        if(path=="c"||path=="r")mesh=TriangleMesh(its_make_cylinder(x,y,2*M_PI/z));
        else if(path!="-"&&path!="+"){
            if(!mesh.ReadSTLFile(path.c_str())){std::cout<<"load-error\n";continue;}
        }else mesh=TriangleMesh(its_make_cube(x,y,z));
        Measuring m(mesh.its);
        if(path=="+"||path=="r"){
            int face,only;Vec3d p;Transform3d world=Transform3d::Identity();
            std::cin>>face>>only>>p.x()>>p.y()>>p.z();
            for(int j=0;j<3;j++)for(int k=0;k<4;k++)std::cin>>world(j,k);
            auto f=m.get_feature(face,p,world,only);
            if(f){
                std::cout<<std::hex<<int(f->get_type());
                emit(f->get_pt1());emit(f->get_pt2());emit(f->get_value());
                if(f->get_pt3())emit(*f->get_pt3());
            }else std::cout<<"none";
            std::cout<<"\n";
            continue;
        }
        std::cout<<std::hex<<m.get_num_of_planes();
        for(int i=0;i<m.get_num_of_planes();i++){
            std::cout<<" f";
            for(int t:m.get_plane_triangle_indices(i))std::cout<<" "<<t;
            for(auto& f:m.get_plane_features(i)){
                std::cout<<" t"<<int(f.get_type());
                emit(f.get_pt1());emit(f.get_pt2());emit(f.get_value());
                if(f.get_pt3())emit(*f.get_pt3());
            }
        }
        std::cout<<"\n";
    }
}
