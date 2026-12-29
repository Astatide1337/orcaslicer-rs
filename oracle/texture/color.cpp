#include "libslic3r/TextureToColor/ColorUtils.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r::tex2color::color_utils;
int main() {
    size_t k,n;
    while(std::cin>>k>>n) {
        ColorList data(n);
        for(auto &c:data) for(auto &v:c) std::cin>>v;
        ClusterParameters p;
        p.cluster_k=k;
        auto centers=k?cluster_k_means(data,p):cluster_adaptive(data,p);
        double distance=calc_rgb_color_difference_by_ciede2000(data.front(),data.back());
        uint64_t bits;
        std::memcpy(&bits,&distance,sizeof(bits));
        std::cout<<"@"<<bits<<" "<<centers.size();
        for(auto &c:centers) for(auto v:c) std::cout<<" "<<v;
        for(auto &c:data) {
            size_t index;
            if(!calc_nearest_color_id(centers,c,index)) return 1;
            std::cout<<" "<<index;
        }
        std::cout<<std::endl;
    }
}
