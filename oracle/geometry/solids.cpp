#include "libslic3r/TriangleMesh.hpp"
#include <cstring>
#include <iostream>
using namespace Slic3r;
template<class T> void bits(T v) {
    uint64_t n=0;
    std::memcpy(&n,&v,sizeof(v));
    std::cout << std::hex << n << std::dec << ' ';
}
int main() {
    int op;
    double r,h,a,b;
    while (std::cin >> op >> r >> h >> a >> b) {
        indexed_triangle_set mesh;
        switch(op) {
            case 0: mesh=its_make_cube(r,h,a); break;
            case 1: mesh=its_make_cylinder(r,h,a); break;
            case 2: mesh=its_make_frustum(r,h,a); break;
            case 3: mesh=its_make_cone(r,h,a); break;
            case 4: mesh=its_make_torus(r,h,a,b); break;
            case 5: mesh=its_make_sphere(r,a); break;
            case 6: mesh=its_make_frustum_dowel(r,h,int(a)); break;
            case 7: mesh=its_make_snap(r,h,float(a),float(b)); break;
        }
        std::cout << mesh.vertices.size() << ' ' << mesh.indices.size() << ' ';
        for (auto &v:mesh.vertices) for (int i=0;i<3;++i) bits(v[i]);
        for (auto &f:mesh.indices) for (int i=0;i<3;++i) std::cout << f[i] << ' ';
        auto m=its_mass_properties(mesh);
        Transform3d t=Transform3d::Identity();
        t.matrix().topRows<3>() << -.3,.1,-.7,10.,.4,1.1,.5,-12.,.03,.8,1.7,13.;
        for (const auto &p:{m,m.transformed(t)}) {
            bits(p.mass); bits(p.volume);
            for (int i=0;i<3;++i) bits(p.center[i]);
            for (int i=0;i<3;++i) for (int j=0;j<3;++j) bits(p.spread(i,j));
        }
        TriangleMesh solid(mesh);
        for (auto box:{solid.transformed_bounding_box(t),solid.transformed_bounding_box(t,13.+h*.25),solid.transformed_bounding_box(t,1e6)}) {
            std::cout << box.defined << ' ';
            if (box.defined) for(auto point:{box.min,box.max}) for(int j=0;j<3;++j) bits(point[j]);
        }
        std::cout << "end\n";
    }
}
