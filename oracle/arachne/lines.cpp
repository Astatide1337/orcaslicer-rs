#include "libslic3r/Arachne/WallToolPaths.hpp"
#include <iostream>
using namespace Slic3r;
using namespace Slic3r::Arachne;
struct Access : WallToolPaths {using WallToolPaths::stitchToolPaths;};
int main(){
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    int width, count;
    while(std::cin >> width >> count){
        std::vector<VariableWidthLines> paths(1);
        while(count--){
            int odd,n; std::cin >> odd >> n;
            ExtrusionLine l(0,odd);
            while(n--){
                coord_t x,y,w; std::cin >> x >> y >> w;
                l.junctions.emplace_back(Point(x,y),w,0);
            }
            paths[0].push_back(l);
        }
        Access::stitchToolPaths(paths,width);
        std::cout << paths[0].size();
        for(auto &l:paths[0]){
            l.simplify(2500000000LL,625000000LL,100000000LL);
            std::cout << ' ' << l.is_odd << ' ' << l.is_closed << ' ' << l.getLength() << ' ' << l.size();
            for(auto &j:l) std::cout << ' ' << j.p.x() << ' ' << j.p.y() << ' ' << j.w;
        }
        std::cout << '\n';
    }
}
