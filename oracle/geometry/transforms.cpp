#include "libslic3r/Geometry.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main() {
    int axis;
    while (std::cin >> axis) {
        Transform3d m=Transform3d::Identity();
        for(int i=0;i<3;++i) for(int j=0;j<4;++j) std::cin >> m(i,j);
        Vec3d v;
        std::cin >> v.x() >> v.y() >> v.z();
        for(int k=0;k<12;++k) {
            Geometry::Transformation t(m);
            switch(k) {
            case 0:t.set_rotation(v);break;
            case 1:t.set_rotation(Axis(axis),v[axis]);break;
            case 2:t.set_scaling_factor(v.cwiseAbs());break;
            case 3:t.set_scaling_factor(Axis(axis),std::abs(v[axis]));break;
            case 4:t.set_mirror(v);break;
            case 5:t.set_mirror(Axis(axis),v[axis]);break;
            case 6:t.reset_rotation();break;
            case 7:t.reset_scaling_factor();break;
            case 8:t.reset_skew();break;
            case 9:t.set_matrix(t.get_matrix_with_applied_shrinkage_compensation(v));break;
            case 10:t=Geometry::Transformation::volume_to_bed_transformation(t,BoundingBoxf3(-v.cwiseAbs(),v.cwiseAbs()*2.));break;
            case 11:t.set_matrix(m.inverse());break;
            }
            for(int i=0;i<3;++i) for(int j=0;j<4;++j) {
                double x=t.get_matrix()(i,j);
                uint64_t bits;
                std::memcpy(&bits,&x,8);
                std::cout << std::hex << bits << ' ';
            }
        }
        std::cout << "end\n";
    }
}
