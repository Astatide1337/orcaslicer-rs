#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "GCode/ConflictChecker.hpp"
#include "GCode/GCodeProcessor.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
template<class T> void bits(T x) {
    uint64_t u=0;
    std::memcpy(&u,&x,sizeof x);
    std::cout<<std::hex<<u<<' '<<std::dec;
}
int main(){
    int ids[6]={},n;
    while(std::cin>>n){
        LineWithIDs lines;
        for(int i=0;i<n;i++){
            int x,y,u,v,id,role;
            std::cin>>x>>y>>u>>v>>id>>role;
            lines.emplace_back(Line(Point(x,y),Point(u,v)),&ids[id],ExtrusionRole(role));
        }
        auto result=ConflictChecker::find_inter_of_lines(lines);
        if(result)std::cout<<(static_cast<const int*>(result->_obj1)-ids)<<' '<<(static_cast<const int*>(result->_obj2)-ids);
        else std::cout<<"-";
        std::string s;
        std::getline(std::cin,s);
        std::replace(s.begin(),s.end(),'|','\n');
        double z=0;Vec3f pos=Vec3f::Zero();
        std::cout<<" "<<GCodeProcessor::get_gcode_last_filament(s)<<" "<<GCodeProcessor::get_last_z_from_gcode(s,z)<<" "<<GCodeProcessor::get_last_position_from_gcode(s,pos)<<" ";
        bits(z);bits(pos.x());bits(pos.y());bits(pos.z());
        for(bool b:{false,true}){
            std::vector<std::string> tags;
            GCodeProcessor::contains_reserved_tags(s,3,tags,b);
            for(auto &v:tags)std::cout<<v<<"|";
        }
        std::cout<<"#\n";
    }
}
