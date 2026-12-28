#include "libslic3r/Arachne/BeadingStrategy/BeadingStrategyFactory.hpp"
#include "libslic3r/Arachne/SkeletalTrapezoidation.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <unordered_map>
using namespace Slic3r;
using namespace Slic3r::Arachne;
struct Inspect : SkeletalTrapezoidation {
    using SkeletalTrapezoidation::SkeletalTrapezoidation;
    void transition(bool outer){
        updateIsCentral();
        filterCentral(scaled<coord_t>(0.02));
        if(outer) filterOuterCentral();
        updateBeadCount();
        filterNoncentralRegions();
        generateTransitioningRibs();
        generateExtraRibs();
    }
};
int main(int argc, char**){
    boost::log::core::get()->set_logging_enabled(false);
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    int step,angle,n;
    while(std::cin >> step >> angle >> n){
        Polygons p(n);
        for(auto &ring:p){
            int k; std::cin >> k;
            while(k--){
                coord_t x,y; std::cin >> x >> y;
                ring.points.emplace_back(x,y);
            }
        }
        auto s = BeadingStrategyFactory::makeStrategy(400000,450000,400000,angle/1000.,true,200000,100000,0.5,0.5,6);
        Inspect st(p,*s,angle/1000.,step,100000,25000,400000);
        if(argc>2){
            std::vector<VariableWidthLines> paths;
            st.generateToolpaths(paths,angle==600);
            std::cout << paths.size();
            for(auto &inset:paths) {
                std::cout << ' ' << inset.size();
                for(auto &line:inset) {
                    std::cout << ' ' << line.inset_idx << ' ' << line.is_odd << ' ' << line.is_closed << ' ' << line.size();
                    for(auto &j:line) std::cout << ' ' << j.p.x() << ' ' << j.p.y() << ' ' << j.w << ' ' << j.perimeter_index;
                }
            }
            std::cout << '\n';
            continue;
        }
        if(argc>1) st.transition(angle==600);
        auto &g=st.graph;
        std::unordered_map<const void*,size_t> ids;
        size_t i=0;
        for(auto &v:g.nodes) ids[&v]=++i;
        i=0;
        for(auto &e:g.edges) ids[&e]=++i;
        std::cout << g.nodes.size() << ' ' << g.edges.size();
        for(auto &v:g.nodes) std::cout << ' ' << v.p.x() << ' ' << v.p.y() << ' ' << v.data.distance_to_boundary << ' ' << ids[v.incident_edge];
        for(auto &e:g.edges) std::cout << ' ' << ids[e.from] << ' ' << ids[e.to] << ' ' << ids[e.prev] << ' ' << ids[e.next] << ' ' << ids[e.twin] << ' ' << int(e.data.type);
        if(argc>1){
            for(auto &v:g.nodes){
                uint32_t bits;
                std::memcpy(&bits,&v.data.transition_ratio,4);
                std::cout << ' ' << v.data.bead_count << ' ' << bits;
            }
            for(auto &e:g.edges) std::cout << ' ' << e.data.isCentral();
        }
        std::cout << '\n';
    }
}
