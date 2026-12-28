// Answers clipping requests with ClipperUtils.cpp. crates/geometry/examples/clip_replay.rs
// answers the same requests; the numbers of the operations are the same in both.
//   op d1 d2 join limit end  then two sets of expolygons:
//   count (contours (points x y ...)...)...
#include "libslic3r/ClipperUtils.hpp"
#include "libslic3r/ExPolygon.hpp"
#include "libslic3r/ShortestPath.hpp"
#include <iostream>
#include <numeric>
using namespace Slic3r;

static ExPolygons read() {
    size_t n; std::cin >> n;
    ExPolygons out(n);
    for (ExPolygon &e : out) {
        size_t contours; std::cin >> contours;
        for (size_t c = 0; c < contours; ++ c) {
            size_t k; std::cin >> k;
            Polygon p;
            for (size_t i = 0; i < k; ++ i) { coord_t x, y; std::cin >> x >> y; p.points.emplace_back(x, y); }
            if (c == 0) e.contour = p; else e.holes.push_back(p);
        }
    }
    return out;
}
static void dump(const Points &p) { std::cout << ' ' << p.size(); for (auto &q : p) std::cout << ' ' << q.x() << ' ' << q.y(); }
static void dump(const Polygons &v) { std::cout << " P" << v.size(); for (auto &p : v) dump(p.points); }
static void dump(const Polylines &v) { std::cout << " L" << v.size(); for (auto &p : v) dump(p.points); }
static void dump(const ExPolygons &v) { std::cout << " E" << v.size(); for (auto &e : v) { std::cout << " (" << e.holes.size(); dump(e.contour.points); for (auto &h : e.holes) dump(h.points); std::cout << ')'; } }
static void dump(const Lines &v) { std::cout << " l" << v.size(); for (auto &l : v) dump(Points{l.a, l.b}); }

int main() {
    std::ios::sync_with_stdio(false);
    int op;
    while (std::cin >> op) {
        float d1, d2; int join, end; double limit;
        std::cin >> d1 >> d2 >> join >> limit >> end;
        const JoinType j = JoinType(join); const EndType e = EndType(end);
        const ExPolygons a = read(), b = read();
        const Polygons pa = to_polygons(a), pb = to_polygons(b);
        const auto safe = d2 > 0 ? ApplySafetyOffset::Yes : ApplySafetyOffset::No;
        Surfaces sa, sb;
        for (auto &x : a) sa.emplace_back(stInternal, x);
        for (auto &x : b) sb.emplace_back(stTop, x);
        // to_lines() and polygons_simplify() read past the end of empty contours.
        Polygons solid, solid_clip;
        for (auto &p : pa) if (p.size() >= 3) solid.push_back(p);
        for (auto &p : pb) if (p.size() >= 3) solid_clip.push_back(p);
        // The outlines as open lines.
        Polylines la, lb;
        for (auto &p : pa) la.emplace_back(p.points);
        std::vector<std::vector<float>> deltas;
        auto spread = [&](const ExPolygon &x, float sign) {
            deltas.clear();
            for (size_t c = 0; c <= x.holes.size(); ++ c) {
                const Points &p = c == 0 ? x.contour.points : x.holes[c - 1].points;
                std::vector<float> v;
                for (size_t i = 0; i < p.size(); ++ i) v.push_back(sign * std::abs(d1) * float(i % 4) / 3.f);
                deltas.push_back(v);
            }
        };
        std::cout << op;
        switch (op) {
        case 0: dump(offset(pa, d1, j, limit)); break;
        case 1: dump(offset_ex(pa, d1, j, limit)); break;
        case 2: dump(offset(a, d1, j, limit)); break;
        case 3: dump(offset_ex(a, d1, j, limit)); break;
        case 4: for (auto &p : pa) dump(offset(p, d1, j, limit)); break;
        case 5: dump(offset(la, std::abs(d1), j, limit, e, d2 > 0 ? 25. : 0.)); break;
        case 6: dump(contour_to_polygons(pa, std::abs(d1) + 2, j, limit)); break;
        case 7: dump(offset2(a, d1, d2, j, limit)); break;
        case 8: dump(offset2_ex(sa, d1, d2, j, limit)); break;
        case 9: dump(closing(pa, std::abs(d1), std::abs(d2), j, limit)); dump(closing_ex(pa, std::abs(d1), std::abs(d2), j, limit)); break;
        case 10: dump(opening(a, std::abs(d1), std::abs(d2), j, limit)); dump(opening(sa, std::abs(d1), std::abs(d2), j, limit)); dump(opening_ex(a, std::abs(d1), j, limit)); break;
        case 11: dump(diff(pa, pb, safe)); dump(diff(a, b, safe)); break;
        case 12: dump(diff_ex(a, b, safe)); dump(diff_ex(sa, pb, safe)); break;
        case 13: dump(intersection(pa, pb, safe)); dump(intersection(a, pb, safe)); break;
        case 14: dump(intersection_ex(a, b, safe)); dump(intersection_ex(pa, pb, safe)); break;
        case 15: dump(xor_ex(a, b, safe)); break;
        case 16: dump(union_(pa)); dump(union_(a)); dump(union_ex(a, pb)); break;
        case 17: for (int f = 0; f < 4; ++ f) { dump(union_ex(pa, PolyFillType(f))); dump(union_(pa, PolyFillType(f))); dump(intersection(pa, pb, PolyFillType(f))); } break;
        case 18: dump(diff_clipped(pa, pb, safe)); dump(diff_clipped(a, b, safe)); dump(intersection_clipped(pa, pb, safe)); break;
        case 19: dump(diff_ex_by_piece(a, pb, safe)); dump(intersection_ex_by_piece(a, pb, safe)); break;
        case 20: dump(diff_expanded(pa, solid_clip, std::abs(d1) + 1)); break;
        case 21: dump(diff_pl(la, b)); dump(intersection_pl(la, pb)); break;
        case 22: dump(diff_pl(pa, pb)); dump(intersection_pl(pa, pb)); break;
        case 23: dump(diff_ln(to_lines(solid), pb)); dump(intersection_ln(to_lines(solid), pb)); break;
        case 24: for (auto &l : la) { Polylines f = intersection_pl(l, pb); restore_source_path_order(l, f); dump(f); } break;
        case 25: dump(top_level_islands(pa)); { ExPolygons nested; dump(top_level_expolygons(a, &nested)); dump(nested); } break;
        case 26: for (auto &p : pa) { auto q = ClipperUtils::interior_point(p); if (q) std::cout << ' ' << q->x() << ' ' << q->y(); else std::cout << " -"; } break;
        case 27: if (! pb.empty()) for (bool entire : {false, true}) dump(ClipperUtils::clip_clipper_polygons_with_subject_bbox(a, get_extents(pb), entire)); break;
        case 28: dump(polygons_simplify(solid, std::abs(d1))); break;
        case 29: for (auto &x : a) { spread(x, 1.f); dump(variable_offset_outer(x, deltas, limit)); dump(variable_offset_outer_ex(x, deltas, limit)); } break;
        case 30: for (auto &x : a) { spread(x, -1.f); dump(variable_offset_inner(x, deltas, limit)); dump(variable_offset_inner_ex(x, deltas, limit)); } break;
        case 31: dump(union_pt_chained_outside_in(pa)); break;
        case 32: dump(union_safety_offset_ex(a)); dump(union_safety_offset(pa)); break;
        }
        std::cout << '\n';
    }
}
