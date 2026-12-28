#include "libslic3r/PerimeterGenerator.hpp"
#include "libslic3r/Feature/FuzzySkin/FuzzySkin.hpp"
#include <iostream>
using namespace Slic3r;
using namespace Slic3r::Feature::FuzzySkin;
int main(){
    int noise,mode,type,n,closed;
    FuzzySkinConfig cfg{};
    while(std::cin >> noise >> mode >> type >> closed >> cfg.layer_id >> cfg.point_distance >> cfg.thickness >> cfg.noise_scale >> cfg.noise_octaves >> cfg.noise_persistence >> n){
        cfg.mode=FuzzySkinMode(mode);
        cfg.noise_type=NoiseType(noise);
        cfg.type=FuzzySkinType(type);
        cfg.ripples_per_layer=17;
        cfg.ripple_offset=23;
        cfg.layers_between_ripple_offset=3;
        Points points(n);
        Arachne::ExtrusionJunctions junctions;
        for(int i=0;i<n;i++){
            auto &p=points[i];
            std::cin >> p.x() >> p.y();
            junctions.emplace_back(p,350000+20000*i,i);
        }
        if(closed) junctions.push_back(junctions.front());
        fuzzy_polyline(points,closed,0.83,cfg);
        fuzzy_extrusion_line(junctions,0.83,0.2,cfg,closed);
        for(int i=0;i<4;i++) std::cout << should_fuzzify(cfg,cfg.layer_id,i/2,i%2);
        std::cout << ' ' << points.size();
        for(auto &p:points) std::cout << ' ' << p.x() << ' ' << p.y();
        std::cout << ' ' << junctions.size();
        for(auto &j:junctions) std::cout << ' ' << j.p.x() << ' ' << j.p.y() << ' ' << j.w << ' ' << j.perimeter_index;
        std::cout << '\n';
    }
}
