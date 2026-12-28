#include "clipper2/clipper.h"
#include "clipper2/clipper.triangulation.h"
#include <cstring>
#include <iostream>
#ifdef USINGZ
using namespace Clipper2Lib_Z;
#else
using namespace Clipper2Lib;
#endif
using namespace std;
Paths64 read_paths() {
  int n;
  cin >> n;
  Paths64 p(n);
  for (auto &v : p) {
    int k;
    cin >> k;
    v.resize(k);
    int i = 0;
    for (auto &q : v) {
      cin >> q.x >> q.y;
#ifdef USINGZ
      q.z = ++i;
#endif
    }
  }
  return p;
}
void coord(int64_t x) { cout << ' ' << x; }
void coord(double x) {
  uint64_t v;
  memcpy(&v, &x, 8);
  cout << ' ' << hex << v << dec;
}
template <class T> void path(const Path<T> &p) {
  cout << ' ' << p.size();
  for (auto q : p) {
    coord(q.x);
    coord(q.y);
#ifdef USINGZ
    coord(q.z);
#endif
  }
}
template <class T> void paths(const Paths<T> &p) {
  cout << ' ' << p.size();
  for (auto &v : p)
    path(v);
}
void tree(const PolyPath64 &t) {
  cout << ' ' << t.Count();
  for (auto &c : t) {
    path(c->Polygon());
    tree(*c);
  }
}
PathsD doubles(const Paths64 &p) {
  PathsD r;
  for (auto &v : p) {
    auto &out = r.emplace_back();
    for (auto q : v)
      out.emplace_back(q.x / 10., q.y / 10.);
  }
  return r;
}
int main() {
  ios::sync_with_stdio(false);
  cin.tie(nullptr);
  int op, a, b, f;
  double d;
  while (cin >> op >> a >> b >> f >> d) {
    auto s = read_paths(), c = read_paths(), o = read_paths();
    Paths64 r, l;
    Rect64 box(-5, -5, 5, 5);
    cout << op;
    switch (op) {
    case 10: {
      coord(Area(s));
      coord(Area(doubles(s)));
      for (auto &v : s) {
        coord(Area(v));
        if (v.size() >= 3) {
          coord(DistanceSqr(v[0], v[1]));
          coord(PerpendicDistFromLineSqrd(v[0], v[1], v[2]));
          coord(CrossProduct(v[0], v[1], v[2]));
          coord(DotProduct(v[0], v[1], v[2]));
        }
      }
      break;
    }
    case 11: {
      auto p = s[0];
      auto less = [](auto x, auto y) { return x.x < y.x; };
      sort(p.begin(), p.end(), less);
      path(p);
      p = s[0];
      make_heap(p.begin(), p.end() - 1, less);
      push_heap(p.begin(), p.end(), less);
      path(p);
      sort_heap(p.begin(), p.end(), less);
      path(p);
      break;
    }
    case 9:
    case 0:
    case 1: {
      Clipper64 cl;
      cl.PreserveCollinear(f & 1);
      cl.ReverseSolution(f & 2);
#ifdef USINGZ
      cl.SetZCallback([](const Point64 &a, const Point64 &b, const Point64 &c,
                         const Point64 &d, Point64 &p) {
        p.z = a.z + 11 * b.z + 121 * c.z + 1331 * d.z;
      });
#endif
      cl.AddSubject(s);
      cl.AddClip(c);
      cl.AddOpenSubject(o);
      if (op == 1) {
        PolyTree64 t;
        cout << ' ' << cl.Execute(ClipType(a), FillRule(b), t, l);
        tree(t);
      } else {
        cout << ' ' << cl.Execute(ClipType(a), FillRule(b), r, l);
        paths(r);
      }
      paths(l);
      break;
    }
    case 12: {
      auto v = doubles(s), pattern = doubles(c);
      RectD bounds(-0.5, -0.5, 0.5, 0.5);
      paths(RectClip(bounds, v, 2));
      paths(RectClipLines(bounds, v, 2));
      paths(InflatePaths(v, d / 10, JoinType(a), EndType(b), 2., 2, 0.01));
      paths(MinkowskiSum(pattern[0], v[0], f & 1, 2));
      PathsD triangles;
      cout << ' ' << int(Triangulate(pattern, 2, triangles, bool(f & 1)));
      paths(triangles);
      break;
    }
    case 13:
    case 2: {
      ClipperOffset co(2, f & 4 ? 0.25 : 0, f & 1, f & 2);
      co.AddPaths(s, JoinType(a), EndType(b));
      if (f & 8)
        co.Execute([d](const Path64 &, const PathD &, size_t i,
                       size_t j) { return d + int((i + j) % 3); },
                   r);
      else
        co.Execute(d, r);
      paths(r);
      break;
    }
    case 3:
      paths(RectClip(box, s));
      break;
    case 4:
      paths(RectClipLines(box, s));
      break;
    case 5:
      cout << ' ' << int(Triangulate(s, r, bool(f & 1)));
      paths(r);
      break;
    case 6:
      paths(a ? MinkowskiSum(c[0], s[0], f & 1)
              : MinkowskiDiff(c[0], s[0], f & 1));
      break;
    case 7:
      paths(SimplifyPaths(s, d, f & 1));
      paths(RamerDouglasPeucker(s, d));
      for (auto &v : s)
        path(TrimCollinear(v, f & 1));
      break;
    case 8: {
      ClipperD cl(2);
      cl.AddSubject(doubles(s));
      cl.AddClip(doubles(c));
      PathsD result;
      cl.Execute(ClipType(a), FillRule(b), result);
      paths(result);
      break;
    }
    }
    cout << '\n';
  }
}
