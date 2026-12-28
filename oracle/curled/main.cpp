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
#undef private
#undef protected
#include "Layer.hpp"
using namespace Slic3r;
#include "Support/SupportSpotsGenerator.hpp"
int main() {
  boost::log::core::get()->set_logging_enabled(false);
  tbb::global_control threads(tbb::global_control::max_allowed_parallelism, 1);
  std::ios::sync_with_stdio(false);
  std::cin.tie(nullptr);
  Print print;
  print.set_status_silent();
  print.is_BBL_printer() = false;
  Model model;
  model.add_object("box", "", make_cube(10, 10, 10))->add_instance();
  auto config = DynamicPrintConfig::full_print_config();
  config.set_deserialize_strict("outer_wall_line_width", "0.45");
  config.set_deserialize_strict("initial_layer_line_width", "0.45");
  print.apply(model, config);
  auto o = print.m_objects.at(0);
  auto reg = print.m_print_regions.at(0);
  SupportSpotsGenerator::Params params({"PLA"}, 0, btNoBrim, 0);
  int count, h, n, x, y;
  while (std::cin >> count >> h) {
    o->clear_layers();
    Layer *prev = nullptr;
    for (int i = 0; i < count; i++) {
      auto l = o->add_layer(i, h / 1000., (i + 1) * h / 1000.,
                            (i + 0.5) * h / 1000.);
      l->lower_layer = prev;
      prev = l;
      auto lr = l->add_region(reg);
      ExtrusionPath p(erExternalPerimeter);
      Polygon poly;
      std::cin >> n;
      while (n--) {
        std::cin >> x >> y;
        p.polyline.points.emplace_back(x, y, 0);
        poly.points.emplace_back(x, y);
      }
      if (poly.points.front() == poly.points.back())
        poly.points.pop_back();
      l->lslices.emplace_back(poly);
      lr->perimeters.append(p);
      if (lr->flow(frExternalPerimeter).width() != 0.45f)
        abort();
    }
    SupportSpotsGenerator::estimate_malformations(o->layers(), params);
    for (auto l : o->layers()) {
      std::cout << " " << l->curled_lines.size();
      for (auto &line : l->curled_lines) {
        uint32_t bits;
        memcpy(&bits, &line.curled_height, 4);
        std::cout << " " << line.a.x() << " " << line.a.y() << " " << line.b.x() << " "
                  << line.b.y() << " " << bits;
      }
    }
    std::cout << "\n";
  }
}
