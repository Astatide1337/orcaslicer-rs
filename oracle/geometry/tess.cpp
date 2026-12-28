#include "libslic3r/Tesselate.hpp"
#include "libslic3r/ExPolygon.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main() {
    int flip,n;
    while(std::cin>>flip>>n){
        ExPolygon p;
        p.holes.resize(n);
        for(int i=0;i<=n;++i){
            auto& ring=i?p.holes[i-1]:p.contour;
            size_t k;
            std::cin>>k;
            ring.points.resize(k);
            for(auto &pt:ring.points)std::cin>>pt.x()>>pt.y();
        }
        for(auto pt:triangulate_expolygon_2d(p,flip)) for(int j=0;j<2;++j){
            uint64_t b;std::memcpy(&b,&pt[j],8);std::cout<<std::hex<<b<<' ';
        }
        std::cout<<"end\n";
    }
}
