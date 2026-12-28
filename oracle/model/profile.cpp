// Model pulls in NSVGUtils. Supply NanoSVG just as the upstream tests do.
#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/Model.hpp"
#include "libslic3r/CustomGCode.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
template<class T> void bits(T x) {
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof(x));
    std::cout << std::hex << u << std::dec << ' ';
}
int main(){
    boost::log::core::get()->set_logging_enabled(false);
    int n;
    while(std::cin>>n){
        Model model;
        auto *o=model.add_object();
        auto &p=o->layer_height_profile;
        auto &q=model.add_object()->layer_height_profile;
        std::cout<<p.id().id-o->id().id<<' '<<p.timestamp_matches(q)<<' ';
        std::vector<double> data;
        for(int i=0;i<n;++i){
            double a,b;std::cin>>a>>b;
            data.push_back(a);data.push_back(b);
            o->layer_config_ranges[{a,b}].set("extruder",i);
        }
        p.set(data);q.assign(p);
        p.set(data); std::cout<<p.timestamp_matches(q)<<' ';
        p.clear();std::cout<<p.timestamp_matches(q)<<' ';
        p.assign(q);
        for(auto x:p.get())bits(x);
        for(auto &[range,config]:o->layer_config_ranges){
            bits(range.first);bits(range.second);std::cout<<config.option("extruder")->getInt()<<' ';
        }
        float x,y,z,r,d;std::cin>>x>>y>>z>>r>>d;
        BrimPoint point(x,y,z,r);
        std::cout<<(point==BrimPoint(x,y,z,r+d))<<' ';
        Transform3d m=Transform3d::Identity();
        for(int i=0;i<3;++i)for(int j=0;j<4;++j)std::cin>>m(i,j);
        point.set_transform(m);
        for(auto t:point.pos)bits(t);
        std::cout<<"end\n";
    }
}
