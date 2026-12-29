#define NANOSVG_IMPLEMENTATION
#include "libslic3r/CutSurface.hpp"
#include "libslic3r/Emboss.hpp"
#include "libslic3r/NSVGUtils.hpp"
#include "libslic3r/TriangleMesh.hpp"
#include <boost/log/core.hpp>
#include <cstring>
#include <iostream>
using namespace Slic3r;
void dump(const indexed_triangle_set &mesh) {
  std::cout << mesh.vertices.size() << ' ' << mesh.indices.size();
  for (const Vec3f &v : mesh.vertices)
    for (float x : v) {
      uint32_t u;
      std::memcpy(&u, &x, 4);
      std::cout << ' ' << std::hex << u << std::dec;
    }
  for (const auto &f : mesh.indices)
    for (int i : f)
      std::cout << ' ' << i;
}
int main() {
  boost::log::core::get()->set_logging_enabled(false);
  int mode, n;
  float height, depth;
  while (std::cin >> mode >> height >> depth >> n) {
    ExPolygon p;
    for (int i = 0; i < n; ++i) {
      int x, y;
      std::cin >> x >> y;
      p.contour.points.emplace_back(x, y);
    }
    indexed_triangle_set mesh;
    mesh.vertices = {
        {-20, -20, 0}, {20, -20, 0}, {20, 20, height}, {-20, 20, 0}};
    mesh.indices = {{0, 1, 2}, {0, 2, 3}};
    Transform3d tr = Transform3d::Identity();
    tr.translate(Vec3d(0, 0, -1));
    tr.scale(.001);
    Emboss::OrthoProject proj(tr, Vec3d(0, 0, height + 2));
    SurfaceCut cut = cut_surface({p}, {mesh}, proj, 1.f / (height + 2));
    dump(cut);
    std::cout << " c " << cut.contours.size();
    for (auto &c : cut.contours) {
      std::cout << ' ' << c.size();
      for (auto i : c)
        std::cout << ' ' << i;
    }
    std::cout << " m ";
    if (!cut.empty()) {
      float front = mode ? .015f : depth, back = mode ? -depth : -.015f;
      Transform3d t = Transform3d::Identity();
      its_transform(cut, t.pretranslate(Vec3d(0, 0, front)));
      dump(cut2model(cut, Emboss::OrthoProject3d(Vec3d(0, 0, back - front))));
    }
    std::cout << std::endl;
  }
}
