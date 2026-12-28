#define NANOSVG_IMPLEMENTATION
#include <nanosvg/nanosvg.h>
#include "libslic3r/Model.hpp"
#include <boost/log/core.hpp>
#include <iostream>
#include <cstring>
using namespace Slic3r;
int main() {
    boost::log::core::get()->set_logging_enabled(false);
    int state;
    while (std::cin >> state) {
        Model model;
        auto *v=model.add_object()->add_volume(TriangleMesh(its_make_cube(4.1,5.2,6.3)));
        auto &paint=v->mmu_segmentation_facets;
        for (int i=0;i<12;++i) {
            std::string text; std::cin >> text;
            if (text!="-") paint.set_triangle_from_string(i,text);
            std::cout << paint.get_triangle_as_string(i) << '/';
        }
        std::cout << ' ';
        for (const auto &mesh : {paint.get_facets(*v,EnforcerBlockerType(state)),paint.get_facets_strict(*v,EnforcerBlockerType(state))}) {
        std::cout << mesh.vertices.size() << ' ' << mesh.indices.size() << ' ';
        for (auto &v:mesh.vertices) for (int i=0;i<3;++i) {
            uint32_t u;
            std::memcpy(&u,&v[i],4);
            std::cout << std::hex << u << std::dec << ' ';
        }
        for (auto &f:mesh.indices) for (int i=0;i<3;++i) std::cout << f[i] << ' ';
        }
        std::cout << "end\n";
    }
}
