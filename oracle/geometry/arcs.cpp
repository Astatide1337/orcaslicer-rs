#include "libslic3r/ArcFitter.hpp"
#include "libslic3r/Geometry/ArcWelder.hpp"
#include <iostream>
#include <cstring>
using namespace Slic3r;
template<class T> void bits(T x) {
    uint64_t n = 0;
    std::memcpy(&n, &x, sizeof(x));
    std::cout << std::hex << n << std::dec << ' ';
}
int main() {
    size_t n;
    double tol;
    while (std::cin >> n >> tol) {
        Points pts(n);
        for (auto &p : pts) std::cin >> p.x() >> p.y();
        Vec2f start = pts.front().cast<float>(), end = pts.back().cast<float>();
        float radius = (end-start).norm() * (n%2 ? 0.75f : -1.25f);
        bool ccw = n%3;
        Vec2f center = Geometry::ArcWelder::arc_center(start, end, radius, ccw);
        bits(center.x()); bits(center.y());
        bits(ArcSegment::calc_arc_length(Vec3f(start.x(),start.y(),0),Vec3f(end.x(),end.y(),0),Vec3f(center.x(),center.y(),0),ccw));
        std::cout << Geometry::ArcWelder::arc_discretization_steps(std::abs(double(radius)), 6.283185307179586, tol+1.) << ' ';
        for (bool simplify : {false, true}) {
            std::vector<PathFittingData> paths;
            if (simplify) ArcFitter::do_arc_fitting_and_simplify(pts, paths, tol);
            else ArcFitter::do_arc_fitting(pts, paths, tol);
            std::cout << paths.size() << ' ';
            for (auto &path : paths) {
                auto &a = path.arc_data;
                std::cout << path.start_point_index << ' ' << path.end_point_index << ' ';
                if (path.is_linear_move()) { std::cout << "L "; continue; }
                std::cout << (a.direction == ArcDirection::Arc_Dir_CCW ? "+" : "-") << ' '
                    << a.center.x() << ' ' << a.center.y() << ' ';
                if (!simplify) {
                    auto p = pts[(path.start_point_index + path.end_point_index)/2];
                    auto copy = a;
                    copy.reverse();
                    std::cout << copy.clip_start(p) << ' ';
                    bits(copy.angle_radians); bits(copy.length);
                    copy = a;
                    std::cout << copy.clip_end(p) << ' ';
                    bits(copy.angle_radians); bits(copy.length);
                }
                for (double x : {a.radius,a.angle_radians,a.length,a.polar_start_theta,a.polar_end_theta}) bits(x);
            }
        }
        for (auto &p : pts) std::cout << p.x() << ' ' << p.y() << ' ';
        std::cout << "end\n";
    }
}
