#include "AABBTreeLines.hpp"
#include "GCode/WipePathHelpers.hpp"
#include <cstring>
#include <iostream>
using namespace Slic3r;
void dump(const Polyline &p) {
  std::cout << " " << p.points.size();
  for (auto q : p.points)
    std::cout << " " << q.x() << " " << q.y();
  std::cout << " " << p.fitting_result.size();
}
int main() {
  std::ios::sync_with_stdio(false);
  std::cin.tie(nullptr);
  int n, m, c, h, x, y;
  double off, len, r;
  while (std::cin >> n >> m >> c >> h >> off >> len >> r >> x >> y) {
    Point w(x, y);
    Polyline p, t;
    ExtrusionPath path(erPerimeter);
    for (int i = 0; i < n + m; i++) {
      std::cin >> x >> y;
      (i < n ? p : t).points.emplace_back(x, y);
      if (i < n)
        path.polyline.points.emplace_back(x, y, 0);
    }
    if (n >= 20 && int(len) % 3 == 0)
      p.simplify_by_fitting_arc(5000);
    auto a = p.first_point(), b = p.last_point();
    int d = wipe_offset_direction(c, h);
    auto dest = wipe_on_loops_destination({path}, off, c, h);
    WipeInwardSupport support;
    support.append(path);
    std::cout << d << " " << support.inner_lines.size() << " " << bool(dest);
    if (dest)
      std::cout << " " << dest->x() << " " << dest->y();
    auto q = p;
    std::cout << " " << offset_wipe_path(q, a, b, w, d, off, len);
    dump(q);
    auto target = t.lines(), current = p.lines(), all = target;
    all.insert(all.end(), current.begin(), current.end());
    AABBTreeLines::LinesDistancer<Line> dt(target), da(all), dc(current);
    auto score = wipe_path_support_score(q, w, dt, da, r);
    uint64_t bits = 0;
    if (score)
      std::memcpy(&bits, &*score, 8);
    std::cout << " " << bool(score) << " " << bits << " "
              << wipe_path_stays_on_material_side(q, w, Vec2d(d, d), dt, dc,
                                                  off, c);
    std::cout << " "
              << offset_wipe_path_toward_support(p, a, b, w, d, off, len,
                                                 target, target, current, r);
    dump(p);
    std::cout << "\n";
  }
}
