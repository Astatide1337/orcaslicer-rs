#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/Model.hpp"
#include "libslic3r/LayOnFace.hpp"
#include "libslic3r/ClipperUtils.hpp"
#include "libslic3r/TriangleMeshSlicer.hpp"
#include <boost/log/core.hpp>
#include <cstring>
#include <iostream>
using namespace Slic3r;
template<class T>void bits(T x){
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof(x));
    std::cout<<std::hex<<u<<std::dec<<' ';
}
// GLGizmoBrimEars.cpp generate_points and first_layer_slicer (one solid).
void ears(const ModelVolume &v,float detection,float angle){
    MeshSlicingParamsEx params;
    params.closing_radius=0.1f;params.extra_offset=0.05f;params.resolution=0.01;
    params.trafo=v.get_matrix();
    auto layer=slice_mesh_ex(v.mesh().its,{0.1f},params).front();
    auto points=[&](Polygon p,bool outer){
        if(detection>0){
            p.points.push_back(p.points.front());
            p.points=MultiPoint::_douglas_peucker(p.points,detection/SCALING_FACTOR);
            if(p.points.size()>4)p.points.pop_back();
        }
        const double threshold=(180-angle)*PI/180.;
        for(auto &pt:outer?p.convex_points(threshold):p.concave_points(threshold)){
            bits(float(pt.x()*SCALING_FACTOR));bits(float(pt.y()*SCALING_FACTOR));bits(float(-0.0001));
        }
    };
    for(auto &ex:diff_ex(union_ex(ExPolygons{},layer),ExPolygons{})){
        points(ex.contour,true);
        for(auto &hole:ex.holes){hole.reverse();points(hole,false);}
    }
}
// Object branch of GLGizmoAlignment.cpp without selection or undo state.
void alignment(Model& model,int mode,int axis){
    BoundingBoxf3 all;
    std::vector<BoundingBoxf3> boxes;
    for(auto *o:model.objects){
        auto b=o->instance_bounding_box(0);
        boxes.push_back(b);
        all.merge(b);
    }
    auto coord=[&](const BoundingBoxf3& b){
        return mode==0 ? b.min[axis] : mode==1 ? b.max[axis] : b.center()[axis];
    };
    std::vector<size_t> order={0,1,2,3};
    if(mode==3)std::sort(order.begin(),order.end(),[&](size_t i,size_t j){return coord(boxes[i])<coord(boxes[j]);});
    double start=coord(boxes[order.front()]);
    double step=(coord(boxes[order.back()])-start)/(order.size()-1);
    for(size_t k=0;k<order.size();++k){
        if(mode==3 && (k==0||k+1==order.size()))continue;
        auto i=order[k];
        double target=mode==3?start+k*step:coord(all);
        double d=target-coord(boxes[i]);
        Vec3d delta=Vec3d::Zero();
        delta[axis]=d;
        if(mode==2||std::abs(d)>1e-6)model.objects[i]->translate_instance(0,delta);
    }
    for(auto *o:model.objects)for(double x:o->instances.front()->get_offset())bits(x);
}
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    double x,y,z,angle;
    float detection,threshold;
    int index;
    while(std::cin>>x>>y>>z>>angle>>detection>>threshold>>index){
        Model model;
        auto *obj=model.add_object();
        auto *v=obj->add_volume(TriangleMesh(its_make_cube(x,y,z)));
        auto *instance=obj->add_instance();
        ears(*v,detection,threshold);
        auto tr=Geometry::rotation_transform(Vec3d(angle,0,0));
        instance->set_transformation(Geometry::Transformation(tr));
        auto planes=lay_on_face_planes(*obj,tr);
        std::cout<<"planes "<<planes.size()<<' ';
        for(auto &p:planes){
            for(double d:p.normal)bits(d);
            for(double d:p.center)bits(d);
            bits(p.area);
        }
        if(!planes.empty()) lay_on_face(*obj,0,planes[index%planes.size()].normal);
        auto m=instance->get_matrix();
        for(int i=0;i<3;i++)for(int j=0;j<4;j++)bits(m(i,j));
        for(int i=1;i<4;i++){
            auto *other=model.add_object();
            other->add_volume(TriangleMesh(its_make_cube(y,z,x)));
            other->add_instance()->set_offset(Vec3d(i*z,i*i*x,angle*i));
        }
        alignment(model,index%4,index%3);
        std::cout<<"end\n";
    }
}
