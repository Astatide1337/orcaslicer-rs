#include "libslic3r/TriangleMesh.hpp"
#include <boost/log/core.hpp>
#include <cstring>
#include <iostream>
using namespace Slic3r;
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    size_t n;
    while(std::cin>>n){
        std::vector<Vec3f> points(n);
        for(auto& p:points) std::cin>>p.x()>>p.y()>>p.z();
        auto h=its_convex_hull(points);
        for(auto &p:h.vertices) std::cout << std::distance(points.begin(),std::find(points.begin(),points.end(),p)) << ' ';
        std::cout << "| ";
        for(auto &face:h.indices) for(int i=0;i<3;++i)std::cout << face[i] << ' ';
        std::cout << "end\n";
    }
}
