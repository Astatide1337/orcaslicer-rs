#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "ClipperUtils.hpp"
#include "GCode/TimelapsePosPicker.hpp"
#include <iostream>
namespace Slic3r {
Point pick_pos_internal(const Point&,const ExPolygons&,const ExPolygons&,bool,const std::optional<Point>&);
}
using namespace Slic3r;
int main(){
    int x,y,u,v,flags,n;
    auto box=[](int x,int y,int w,int h){return Polygon({Point(x,y),Point(x+w,y),Point(x+w,y+h),Point(x,y+h)});};
    while(std::cin>>x>>y>>u>>v>>flags>>n){
        Polygons avoid,block;
        while(n--){
            int a,b,w,h;
            std::cin>>a>>b>>w>>h;
            avoid.push_back(box(a,b,w,h));
            if(n%2)block.push_back(avoid.back());
        }
        auto area=opening_ex(diff_ex(Polygons{box(0,0,256000000,256000000)},union_(avoid)),scale_(5));
        std::optional<Point> far;
        if(flags&1)far=Point(u,v);
        auto p=pick_pos_internal(Point(x,y),area,union_ex(block),flags&2,far);
        std::cout<<p.x()<<" "<<p.y()<<"\n";
    }
}
