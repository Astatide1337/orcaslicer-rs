#include "libslic3r/Arachne/BeadingStrategy/BeadingStrategyFactory.hpp"
#include <boost/log/core.hpp>
#include <cstring>
#include <iostream>
using namespace Slic3r::Arachne;
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);
    int outer, inner, len, thin, bead, feature, limit, offset, radius, thickness, lower, count;
    float angle;
    double split, add, ratio;
    while (std::cin >> outer >> inner >> len >> angle >> thin >> bead >> feature >> split >> add
                    >> limit >> offset >> radius >> ratio >> thickness >> lower >> count) {
        auto s = BeadingStrategyFactory::makeStrategy(outer,inner,len,angle,thin,bead,feature,split,add,limit,offset,radius,ratio);
        auto n = s->getOptimalBeadCount(thickness);
        auto b = s->compute(thickness,count < 0 ? n : count);
        float anchor = s->getTransitionAnchorPos(lower);
        uint32_t bits; std::memcpy(&bits,&anchor,4);
        std::cout << n << ' ' << s->getOptimalThickness(lower) << ' ' << s->getTransitionThickness(lower)
                  << ' ' << s->getTransitioningLength(lower) << ' ' << bits << ' ' << b.total_thickness << ' ' << b.left_over;
        for (size_t i=0;i<b.bead_widths.size();++i)
            std::cout << ' ' << b.bead_widths[i] << ' ' << b.toolpath_locations[i];
        std::cout << '\n';
    }
}
