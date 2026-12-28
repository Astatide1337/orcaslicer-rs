#include "ExPolygon.hpp"
#include "Polyline.hpp"
#include "Point.hpp"
#include "Line.hpp"
#include "Int128.hpp"
#include <bit>
using namespace Slic3r;
void emit(double x) { std::cout << std::hex << std::bit_cast<uint64_t>(x) << std::dec << ' '; }
void emit(Point p) { std::cout << p.x() << ' ' << p.y() << ' '; }
void emit(Point3 p) { emit(p.to_point()); std::cout << p.z() << ' '; }
void emit(bool ok, const Point &p) { if (ok) emit(p); else std::cout << "- "; }
int main() {
    Point3 x,y,z,w;
    int large;
    double angle;
    while (std::cin >> large >> angle >> x.x() >> x.y() >> x.z()
           >> y.x() >> y.y() >> y.z() >> z.x() >> z.y() >> z.z() >> w.x() >> w.y() >> w.z()) {
        SCALING_FACTOR = large ? SCALING_FACTOR_INTERNAL_LARGE_PRINTER : SCALING_FACTOR_INTERNAL;
        Point a=x.to_point(),b=y.to_point(),c=z.to_point(),d=w.to_point(),p;
        Line l(a,b),m(c,d);
        Line3 r(x,y);
        Points pts{a,b,d};
        emit(SCALED_EPSILON);
        emit(Point::new_scale(angle,-angle));
        std::cout << scaled(float(angle)) << ' ' << fast_round_up<coord_t>(angle) << ' ';
        emit(unscaled(a.x()));
        emit(a.rotated(angle)); emit(a.rotated(angle,c)); emit(x.rotated(angle,z));
        emit(c.ccw(a,b)); emit(c.ccw_angle(a,b));
        std::cout << int128::orient(a,b,c) << ' ' << int128::cross(a,b) << ' '
                  << Int128::compare_rationals_filtered(a.x(),a.y(),b.x(),b.y()) << ' ' << c.nearest_point_index(pts) << ' ';
        emit(c.projection_onto(l)); emit(z.projection_onto(r));
        emit(r.length()); emit(l.length()); emit(l.orientation()); emit(l.direction());
        emit(l.perp_distance_to(c)); emit(l.distance_to_squared(c,&p)); emit(p);
        emit(l.distance_to_infinite_squared(c,&p)); emit(p);
        emit(l.intersection(m,&p),p); emit(l.intersection_infinite(m,&p),p);
        std::cout << l.parallel_to(m) << ' ' << l.perpendicular_to(m) << ' ';
        l.extend(angle); emit(l.a); emit(l.b);
        // Bound differences to keep Polygon.cpp signed int64 products in range.
        auto small=[](Point q){ return Point(q.x()%500000000, q.y()%500000000); };
        Points ring{small(a),small(b),small(c),small(d)};
        Point query=small(w.to_point()+Point(x.z(),y.z()));
        Polygon poly(ring);
        Polyline path(ring);
        emit(path.length()); emit(poly.length()); emit(poly.area());
        if (poly.area()!=0.) emit(poly.centroid());
        emit(poly.point_projection(query)); emit(query.projection_onto(path));
        std::cout << contains(poly,query,true) << ' ' << contains(poly,query,false) << ' ';
        Line probe(query,Point(0,0));
        emit(poly.intersection(probe,&p),p); emit(poly.first_intersection(probe,&p),p);
        Points hits; poly.intersections(probe,&hits);
        auto dump=[](const Points &ps){std::cout << ps.size() << ' '; for(auto pt:ps) emit(pt);};
        dump(hits);
        Polygon hole{Point(-1,-1),Point(-1,1),Point(1,1),Point(1,-1)};
        ExPolygon ex(poly,hole);
        emit(ex.area()); emit(ex.point_projection(query));
        std::cout << ex.is_valid() << ' ' << ex.contains(query,true) << ' ' << ex.contains(query,false) << ' ';
        poly.rotate(angle,query); dump(poly.points);
        poly.douglas_peucker(std::abs(angle)); dump(poly.points);
        path.simplify(std::abs(angle)); dump(path.points);
        path.clip_end(std::abs(angle)); dump(path.points);
        std::cout << '\n';
    }
}
