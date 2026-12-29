#include "libslic3r/TextureToColor/TextureToColor.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r::tex2color;
int main(){
    size_t k;
    float x,y,z;
    while(std::cin>>k>>x>>y>>z) {
        TriMesh in,out;
        in.vertices={{0,0,0},{x,0,0},{0,y,0},{0,0,z}};
        in.indices={{0,2,1},{0,1,3},{1,2,3},{2,0,3}};
        std::vector<std::array<float,4>> colors(4);
        for(auto &c:colors) for(int i=0;i<3;i++){std::cin>>c[i];c[i]/=255.f;}
        std::vector<std::array<size_t,3>> result;
        TextureToColorSettings settings;
        settings.target_colors_num=k;
        if(!ClusterAndSmooth(in,{{0,0,0}},out,result,settings,nullptr,nullptr,colors)) return 1;
        std::cout<<"@"<<out.vertices.size();
        for(auto &v:out.vertices) for(int i=0;i<3;i++) {
            uint32_t b;
            std::memcpy(&b,&v[i],4);
            std::cout<<" "<<b;
        }
        for(size_t i=0;i<out.indices.size();i++) {
            for(int j=0;j<3;j++) std::cout<<" "<<out.indices[i][j];
            for(auto c:result[i]) std::cout<<" "<<c;
        }
        std::cout<<std::endl;
    }
}
