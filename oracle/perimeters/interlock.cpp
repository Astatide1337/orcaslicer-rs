// Supply only the layer storage and precomputed region flows used by the original generator.
#include "libslic3r/Print.hpp"
#include "libslic3r/Layer.hpp"
#include "libslic3r/MultiMaterialSegmentation.hpp"
#include "libslic3r/Feature/Interlocking/VoxelUtils.hpp"
#include <iostream>
namespace Slic3r {
struct TestRegion {
    int id, width;
    int extruder(FlowRole) const {return id;}
    const TestRegion &flow(const struct TestObject&, FlowRole, double) const {return *this;}
    int scaled_width() const {return width;}
};
struct TestSlices { SurfaceCollection slices; };
struct TestLayer {
    std::vector<TestSlices> regions;
    TestSlices *get_region(size_t i){return &regions[i];}
};
struct TestObject {
    PrintObjectConfig cfg;
    std::vector<TestRegion> regions;
    std::vector<TestLayer> layers;
    size_t layer_count() const {return layers.size();}
    TestLayer *get_layer(size_t i){return &layers[i];}
    size_t num_printing_regions() const {return regions.size();}
    const TestRegion &printing_region(size_t i) const {return regions[i];}
    const auto &config() const {return cfg;}
};
}
#define PrintObject TestObject
#define PrintRegion TestRegion
#define InterlockingGenerator TestGenerator
#include "libslic3r/Feature/Interlocking/InterlockingGenerator.cpp"
using namespace Slic3r;
int main(){
    int n,r;
    while(std::cin>>n>>r){
        TestObject o;
        auto &c=o.cfg;
        c.interlocking_beam.value=true;
        std::cin>>c.interlocking_orientation.value>>c.interlocking_beam_width.value>>c.interlocking_beam_layer_count.value>>c.interlocking_depth.value>>c.interlocking_boundary_avoidance.value;
        o.regions.resize(r);
        for(auto &reg:o.regions) std::cin>>reg.id>>reg.width;
        o.layers.resize(n);
        for(auto &l:o.layers){
            l.regions.resize(r);
            for(auto &reg:l.regions){
                int k; std::cin>>k;
                ExPolygon e;
                while(k--){int x,y;std::cin>>x>>y;e.contour.append({x,y});}
                if(!e.contour.empty()) reg.slices.append(ExPolygons{e},stInternal);
            }
        }
        TestGenerator::generate_interlocking_structure(&o,[]{});
        for(auto &l:o.layers)for(auto &reg:l.regions){
            std::cout<<"|";
            for(auto &e:reg.slices.surfaces)
                for(auto &p:to_polygons(e.expolygon)){
                    std::cout<<p.size();
                    for(auto &q:p.points) std::cout<<" "<<q.x()<<" "<<q.y();
                    std::cout<<";";
                }
        }
        std::cout<<"\n";
    }
}
