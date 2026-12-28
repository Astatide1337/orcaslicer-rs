#include "libslic3r/Triangulation.hpp"
#include <iostream>
using namespace Slic3r;
int main(){
    size_t count;
    while(std::cin>>count){
        ExPolygon p;
        p.holes.resize(count);
        for(size_t i=0;i<=count;++i){
            auto& ring=i?p.holes[i-1]:p.contour;
            size_t n;std::cin>>n;ring.points.resize(n);
            for(auto &v:ring.points)std::cin>>v.x()>>v.y();
        }
        for(auto f:Triangulation::triangulate(p))std::cout<<f.x()<<' '<<f.y()<<' '<<f.z()<<' ';
        std::cout<<"end\n";
    }
}
