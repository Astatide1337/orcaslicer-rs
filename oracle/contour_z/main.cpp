#define NANOSVG_IMPLEMENTATION
#include "Model.hpp"
#include <any>
#include <boost/log/core.hpp>
#include <cinttypes>
#include <fstream>
#include <iostream>
#include <map>
#include <nanosvg/nanosvg.h>
#include <nlohmann/json.hpp>
#include <sstream>
#include <tbb/tbb.h>
#include <variant>
#define private public
#define protected public
#include "Print.hpp"
#include "Layer.hpp"
#undef private
#undef protected
using namespace Slic3r;
#include "SLA/IndexedMesh.hpp"
int main() {
  std::ios::sync_with_stdio(false);
  std::cin.tie(nullptr);
  PrintRegion reg;
  int h, min_z, angle, role, enabled, perimeter, n, x, y, z;
  ExtrusionRole roles[] = {erExternalPerimeter, erPerimeter, erTopSolidInfill,
                           erIroning, erInternalInfill};
  while (std::cin >> h >> min_z >> angle >> role >> enabled >> perimeter >> n) {
    reg.m_config.zaa_enabled.value = enabled;
    reg.m_config.zaa_min_z.value = min_z / 1000.;
    reg.m_config.zaa_minimize_perimeter_height.value = angle;
    indexed_triangle_set its;
    for (auto v : {Vec2f(-4, -4), Vec2f(4, -4), Vec2f(4, 4), Vec2f(-4, 4),
                   Vec2f(0, 0)}) {
      std::cin >> z;
      its.vertices.emplace_back(v.x(), v.y(), z / 1000000.f);
    }
    for (int i = 0; i < 4; i++)
      its.indices.emplace_back(i, (i + 1) % 4, 4);
    sla::IndexedMesh mesh(its);
    mesh.ground_level_offset(-mesh.ground_level());
    Layer layer(1, nullptr, h / 1000., 1., 1. - h / 2000.);
    auto lr = layer.add_region(&reg);
    auto &collection = perimeter ? lr->perimeters : lr->fills;
    ExtrusionPath p(roles[role], 0.1, 0.45f, h / 1000.f);
    while (n--) {
      std::cin >> x >> y >> z;
      p.polyline.points.emplace_back(x, y, z);
    }
    collection.append(p);
    layer.make_contour_z(mesh);
    auto &out = *static_cast<ExtrusionPath *>(collection.entities.at(0));
    std::cout << out.z_contoured << " " << out.polyline.points.size() << " "
              << out.polyline.fitting_result.size();
    for (auto q : out.polyline.points)
      std::cout << " " << q.x() << " " << q.y() << " " << q.z();
    std::cout << "\n";
  }
}
