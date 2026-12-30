#include "libslic3r/TextureToColor/ColorUtils.hpp"
#include "libslic3r/TextureToColor/TriMesh.hpp"
#include <cstring>
#include <iostream>
using namespace Slic3r::tex2color;
using namespace Slic3r::tex2color::color_utils;
int main() {
  size_t level, n, m;
  while (std::cin >> level >> n >> m) {
    TriMesh t;
    t.vertices.resize(n);
    t.indices.resize(m);
    std::vector<size_t> labels(m);
    for (auto &p : t.vertices)
      std::cin >> p[0] >> p[1] >> p[2];
    for (auto &f : t.indices)
      std::cin >> f[0] >> f[1] >> f[2];
    for (auto &v : labels)
      std::cin >> v;
    SmoothParameters s;
    s.smooth_weight = level / 10.;
    bool ok = smooth_region(t, labels, s);
    std::cout << "@" << ok;
    for (auto v : labels)
      std::cout << " " << v;
    for (auto &p : t.vertices)
      for (int i = 0; i < 3; ++i) {
        uint32_t bits;
        std::memcpy(&bits, &p[i], 4);
        std::cout << " " << bits;
      }
    for (auto &f : t.indices)
      std::cout << " " << f[0] << " " << f[1] << " " << f[2];
    std::cout << std::endl;
  }
}
