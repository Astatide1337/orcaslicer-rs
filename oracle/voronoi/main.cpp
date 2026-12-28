#include <boost/polygon/segment_data.hpp>
#include <boost/polygon/voronoi.hpp>
#include <boost/version.hpp>
#include <chrono>
#include <cstring>
#include <iostream>
using namespace boost::polygon;
static_assert(BOOST_VERSION == 108400);
using P = point_data<int64_t>;
using S = segment_data<int64_t>;
uint64_t bits(double d) {
  uint64_t b;
  memcpy(&b, &d, 8);
  return b;
}
int main(int argc, char **) {
  std::ios::sync_with_stdio(false);
  std::cin.tie(nullptr);
  size_t n, m;
  while (std::cin >> n >> m) {
    std::vector<P> p(n);
    std::vector<S> s(m);
    auto read = []() {
      int64_t x, y;
      std::cin >> x >> y;
      return P(x, y);
    };
    for (auto &v : p)
      v = read();
    for (auto &v : s) {
      auto a = read();
      v = S(a, read());
    }
    auto start = std::chrono::steady_clock::now();
    voronoi_diagram<double> d;
    construct_voronoi(p.begin(), p.end(), s.begin(), s.end(), &d);
    if (argc > 1) {
      std::cout << d.num_edges() << " "
                << std::chrono::duration<double>(
                       std::chrono::steady_clock::now() - start)
                       .count()
                << "\n";
      continue;
    }
    std::cout << d.num_cells() << "," << d.num_vertices() << ","
              << d.num_edges();
    auto e = [&](auto a) { return a ? a - d.edges().data() : -1; };
    auto v = [&](auto a) { return a ? a - d.vertices().data() : -1; };
    for (auto &c : d.cells())
      std::cout << " C" << c.source_index() << "," << c.source_category() << ","
                << e(c.incident_edge()) << "," << c.color();
    for (auto &a : d.vertices())
      std::cout << " V" << std::hex << bits(a.x()) << "," << bits(a.y())
                << std::dec << "," << e(a.incident_edge()) << "," << a.color();
    for (auto &a : d.edges())
      std::cout << " E" << a.cell() - d.cells().data() << "," << v(a.vertex0())
                << "," << v(a.vertex1()) << "," << e(a.twin()) << ","
                << e(a.next()) << "," << e(a.prev()) << "," << e(a.rot_next())
                << "," << e(a.rot_prev()) << "," << a.is_linear()
                << a.is_primary() << a.is_finite() << "," << a.color();
    std::cout << "\n";
  }
}
