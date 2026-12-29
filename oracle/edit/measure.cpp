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
SurfaceFeature read_feature(){
    int t; Vec3d a,b; double r;
    std::cin>>t>>a.x()>>a.y()>>a.z()>>b.x()>>b.y()>>b.z()>>r;
    SurfaceFeature f(SurfaceFeatureType(t),a,b,std::nullopt,r);
    f.world_plane_features=std::make_shared<std::vector<SurfaceFeature>>();
    return f;
}
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    bool centers;
    while(std::cin>>centers){
        auto a=read_feature(),b=read_feature();
        auto r=get_measurement(a,b,centers);
        auto s=get_assembly_action(a,b);
        std::cout<<can_set_xyz_distance(a,b)<<s.can_set_to_parallel<<s.can_set_to_center_coincidence
                 <<s.can_set_feature_1_reverse_rotation<<s.can_set_feature_2_reverse_rotation
                 <<s.can_around_center_of_faces<<s.has_parallel_distance;
        emit(s.angle_radian);
        if(s.has_parallel_distance)emit(s.parallel_distance);
        for(auto d:{r.distance_strict,r.distance_infinite}){
            std::cout<<" "<<bool(d);
            if(d){emit(d->dist);emit(d->from);emit(d->to);}
        }
        if(auto v=r.distance_xyz){std::cout<<" xyz";emit(*v);}
        if(auto g=r.angle){
            std::cout<<" angle "<<g->coplanar;
            emit(g->angle);emit(g->center);emit(g->e1.first);emit(g->e1.second);
            emit(g->e2.first);emit(g->e2.second);emit(g->radius);
        }
        std::cout<<"\n";
    }
}
