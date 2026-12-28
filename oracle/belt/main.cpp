#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/BeltSliceStrategy.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
using B = BeltTransformPipeline;
void emit(double x) {
    uint64_t u;
    std::memcpy(&u,&x,8);
    std::cout << std::hex << u << ' ';
}
void matrix(const Transform3d &t) {
    for (int i=0;i<3;++i) for(int j=0;j<4;++j) emit(t(i,j));
}
int main(){
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    PrintConfig c;
    c.printable_area.values = {{0,0},{217,0},{217,233},{0,233}};
    c.printable_height.value = 310;
    int enabled,inf,axis,decouple,x,y,z,count;
    double angle,tilt;
    while(std::cin >> enabled >> inf >> axis >> angle >> decouple >> tilt >> x >> y >> z){
        c.belt_printer.value=enabled;
        c.belt_printer_infinite_y.value=inf;
        c.belt_slice_rotation.value=BeltRotationAxis(axis);
        c.belt_slice_rotation_angle.value=angle;
        c.belt_frame_tilt_decouple.value=decouple;
        c.belt_frame_tilt_angle.value=tilt;
        c.gcode_remap_x.value=RemapAxis(x);
        c.gcode_remap_y.value=RemapAxis(y);
        c.gcode_remap_z.value=RemapAxis(z);
        Vec3d lo,hi;
        for(auto *v:{&lo,&hi}) for(int j=0;j<3;j++) std::cin>>(*v)[j];
        auto physical=B::physical_tilt(c.belt_slice_rotation.value,angle);
        emit(B::axis_remap_enabled(c)); emit(B::has_rotation(c)); emit(physical.tilt_x_deg);emit(physical.tilt_y_deg);
        matrix(B::build_forward_transform(c)); matrix(B::build_gcode_back_transform(c));
        auto edge=B::infinite_axis_edge(c);
        emit(edge?edge->axis:-1);emit(edge && edge->at_max);
        B::BeltFloorParams f;
        emit(B::floor_shear(c,f));emit(f.shear_factor);emit(f.from_axis);emit(B::frame_margin(f));
        auto h=B::compute_belt_height_and_floor(c,BoundingBoxf3(lo,hi),hi.z()-lo.z());
        emit(h.object_height);emit(h.floor_params.z_shift);
        Transform3d t=Transform3d::Identity();
        for(int i=0;i<3;i++)for(int j=0;j<4;j++)std::cin>>t(i,j);
        Model model;
        auto *obj=model.add_object();
        std::cin>>count;
        while(count--){
            int part; Vec3d offset;
            std::cin>>part>>offset.x()>>offset.y()>>offset.z();
            TriangleMesh mesh;
            for(int i=0;i<3;i++){
                float a,b,d; std::cin>>a>>b>>d;
                mesh.its.vertices.emplace_back(a,b,d);
            }
            mesh.its.indices.emplace_back(0,1,2);
            obj->add_volume(std::move(mesh),part?ModelVolumeType::MODEL_PART:ModelVolumeType::NEGATIVE_VOLUME,false)->set_offset(offset);
        }
        double minz=-999;
        BeltSliceStrategy::apply_preslice_transforms(t,c,obj->volumes,&minz);
        matrix(t);uint64_t bits; std::memcpy(&bits,&minz,8);std::cout<<bits;std::cout<<'\n';
    }
}
