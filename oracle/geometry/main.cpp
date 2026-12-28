#include "AABBTreeLines.hpp"
#include "KDTreeIndirect.hpp"
#include "EdgeGrid.hpp"
#include "Surface.hpp"
#include "Geometry.hpp"
#include "Geometry/ConvexHull.hpp"
#include "Circle.hpp"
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
int main(int argc,char**) {
    int case_id=0;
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
        BoundingBox box(ring);
        std::cout << box.defined << ' ' << box.contains(query) << ' ';
        emit(box.min); emit(box.max); emit(box.center()); emit(box.area()); emit(box.radius());
        auto turned=box.rotated(angle,query); emit(turned.min); emit(turned.max);
        Surface surface(SurfaceType(std::abs(a.x()%stCount)),ex);
        std::cout << surface.is_internal() << ' ' << surface.is_solid() << ' ' << surface.is_bridge() << ' ';
        dump(Geometry::convex_hull(ring).points);
        Circle circle;
        if(Circle::try_create_circle(ring[0],ring[1],ring[2],1e12,circle)){
            emit(circle.center); emit(circle.radius); emit(circle.get_closest_point(query)); emit(circle.get_polar_radians(query));
        }else std::cout << "- ";
        emit(Geometry::rad2deg_dir(angle));
        Vec3d angles(angle, double(a.x())/1e8,double(b.y())/1e8);
        auto transform=Geometry::assemble_transform(Vec3d(1,2,3),angles,Vec3d(1.25,2.5,3.75),Vec3d(large?-1:1,1,1));
        for(int i=0;i<3;i++) for(int j=0;j<4;j++) emit(transform(i,j));
        auto euler=Geometry::extract_euler_angles(transform);
        for(int i=0;i<3;i++) emit(euler[i]);
        Points cloud=ring;
        for (size_t i=0;i<12;i++) cloud.push_back(Line(cloud[i],cloud[i+1]).midpoint());
        auto coord=[&](size_t i,size_t j){return double(cloud[i][j]);};
        KDTreeIndirect<2,double,decltype(coord)> kd(coord,cloud.size());
        Vec2d origin=query.cast<double>();
        auto indices=[](auto ids){std::cout << ids.size() << ' '; for(auto i:ids) std::cout << i << ' ';};
        indices(find_closest_points<3>(kd,origin));
        indices(find_nearby_points(kd,origin,1.e8));
        indices(find_nearby_points(kd,origin,2.e9));
        std::vector<Linef> lines;
        for(size_t i=1;i<cloud.size();i++) lines.emplace_back(cloud[i-1].cast<double>(),cloud[i].cast<double>());
        auto tree=AABBTreeLines::build_aabb_tree_over_indexed_lines(lines);
        size_t idx=0; Vec2d closest(0,0);
        emit(AABBTreeLines::squared_distance_to_indexed_lines(lines,tree,origin,idx,closest));
        std::cout << idx << ' '; emit(closest.x()); emit(closest.y());
        indices(AABBTreeLines::all_lines_in_radius(lines,tree,origin,1.e16));
        EdgeGrid::Grid grid;
        std::vector<Points> contours{ring};
        grid.create(contours,100000000,false);
        std::cout << grid.rows() << ' ' << grid.cols() << ' ';
        auto visit=[&](size_t row,size_t col){
            std::cout << row << ' ' << col << ' ';
            auto [first,last]=grid.cell_data_range(row,col);
            std::cout << (last-first) << ' ';
            for(;first!=last;++first) std::cout << first->second << ' ';
            return true;
        };
        grid.visit_cells_intersecting_line(ring[0],ring[2],visit);
        if(large) transform(0,1)+=0.125;
        Geometry::Transformation object(transform);
        Transform3d rotation=object.get_rotation_matrix(), scaling=object.get_scaling_factor_matrix();
        auto mirror=object.get_mirror(), angles_out=object.get_rotation();
        for(int i=0;i<3;i++){
            for(int j=0;j<3;j++){emit(rotation(i,j));emit(scaling(i,j));}
            emit(mirror[i]);emit(angles_out[i]);
        }
        Polyline3 three(Points3{x,y,z,w}), before3,after3;
        auto dump3=[](const Points3 &ps){std::cout << ps.size() << ' '; for(auto pt:ps) emit(pt);};
        emit(three.length());
        three.split_at_length(three.length()*0.37,&before3,&after3);
        dump3(before3.points);dump3(after3.points);
        three.split_at(query,&before3,&after3);
        dump3(before3.points);dump3(after3.points);
        three.simplify(std::abs(angle));three.clip_end(std::abs(angle));dump3(three.points);
        Polyline pl(ring),before,after;
        pl.split_at_length(pl.length()*0.37,&before,&after);dump(before.points);dump(after.points);
        pl.split_at(query,&before,&after);dump(before.points);dump(after.points);
        dump(pl.equally_spaced_points(2.e8));
        std::cout << pl.is_straight() << ' ';
        ThickPolyline thick;
        thick.points=ring;thick.points.push_back(ring.front());
        thick.width={1,2,3,4,5,6,7,1};thick.start_at_index(2);thick.reverse();dump(thick.points);
        for(auto line:thick.thicklines()){emit(line.a_width);emit(line.b_width);}
        auto hit=grid.closest_point_signed_distance(query,250000000);
        if(hit.valid()){
            std::cout << hit.contour_idx << ' ' << hit.start_point_idx << ' ';
            emit(hit.distance);emit(hit.t);
        }else std::cout << "- ";
        Pointf3s vertices{x.cast<double>(),y.cast<double>(),z.cast<double>(),w.cast<double>()};
        BoundingBoxf3 bb(vertices);
        auto moved=bb.transformed(transform);
        for(int i=0;i<3;i++){emit(moved.min[i]);emit(moved.max[i]);}
        emit(bb.radius());
        Vec4d four(angle,angles[1],angles[2],1.);
        emit(four.squaredNorm());
        Vec4f fourf=four.cast<float>();
        std::cout << std::hex << std::bit_cast<uint32_t>(fourf.squaredNorm()) << std::dec << ' ';
        Vec3d applied=transform*vertices.front();
        Vec3f appliedf=transform.cast<float>()*vertices.front().cast<float>();
        for(int i=0;i<3;i++){emit(applied[i]);std::cout << std::hex << std::bit_cast<uint32_t>(appliedf[i]) << std::dec << ' ';}
        auto cp=ex.contour;
        dump(cp.convex_points(0.)); dump(cp.concave_points(PI/2));
        std::cout << polygon_is_convex(cp.points) << ' ' << has_duplicate_points(ex) << ' ';
        auto ext=get_extents_rotated(ex,angle);emit(ext.min);emit(ext.max);std::cout << ext.defined << ' ';
        dump(cp.transform(transform).points);
        cp.densify(2.e8f);dump(cp.points);
        remove_collinear(cp);dump(cp.points);
        cp=ex.contour;std::cout << remove_sticks(cp) << ' ';dump(cp.points);
        std::cout << remove_same_neighbor(cp) << ' ';dump(cp.points);
        auto access=[&](size_t i){return &cloud[i];};
        ClosestPointInRadiusLookup<size_t,decltype(access)> lookup(200000000,access);
        for(size_t i=0;i<cloud.size();i++) lookup.insert(i);
        auto all=lookup.find_all(query);
        std::cout << all.size() << ' ';
        for(auto [i,dist]:all){std::cout << *i << ' ';emit(dist);}
        lookup.erase(1);
        auto [id,dist]=lookup.find(query);
        if(id){std::cout << *id << ' ';emit(dist);}else std::cout << "- ";
        std::cout << AABBTreeLines::point_outside_closed_contours(lines,tree,origin) << ' ';
        Linef ray(origin,Vec2d(0,0));
        auto crossings=AABBTreeLines::get_intersections_with_line<false,Vec2d>(lines,tree,ray);
        std::cout << crossings.size() << ' ';
        for(auto [pos,i]:crossings){emit(pos.x());emit(pos.y());std::cout << i << ' ';}
        if(!has_duplicate_successive_points(ring)&&Circle::try_create_circle(ring,1e12,2e8,circle)){
            emit(circle.center);emit(circle.radius);
        }else std::cout << "- ";
        grid.calculate_sdf();
        std::cout << std::hex << std::bit_cast<uint32_t>(grid.signed_distance_bilinear(query)) << std::dec << ' ';
        auto loops=grid.contours_simplified(16,large);
        std::cout << loops.size() << ' ';
        for(auto &loop:loops) dump(loop.points);
        auto edges=grid.intersecting_edges();
        std::cout << edges.size() << ' ';
        for(const auto &edge:edges) std::cout << edge.first.second << ' ' << edge.second.second << ' ';
        std::vector<Vec3i32> faces{{0,1,2},{0,2,3},{0,3,1},{1,3,2}};
        auto triangles=AABBTreeIndirect::build_aabb_tree_over_indexed_triangle_set(vertices,faces);
        Vec3d origin3(query.x(),query.y(),angle);
        Vec3d dir=0.25*(vertices[0]+vertices[1]+vertices[2]+vertices[3])-origin3;
        igl::Hit<float> first;
        if(AABBTreeIndirect::intersect_ray_first_hit(vertices,faces,triangles,origin3,dir,first)){
            std::cout << first.id << ' ' << std::hex << std::bit_cast<uint32_t>(first.t) << ' ' << std::bit_cast<uint32_t>(first.u) << ' ' << std::bit_cast<uint32_t>(first.v) << std::dec << ' ';
        }else std::cout << "- ";
        Vec3d closest3=Vec3d::Zero();size_t tri_idx=0;
        double distance3=AABBTreeIndirect::squared_distance_to_indexed_triangle_set(vertices,faces,triangles,origin3,tri_idx,closest3);
        if(std::isfinite(distance3)){
            emit(distance3);std::cout << tri_idx << ' ';for(int i=0;i<3;++i)emit(closest3[i]);
        }else std::cout << "- ";
        if(argc==1 || case_id++<16){
            std::vector<igl::Hit<float>> hits;
            AABBTreeIndirect::intersect_ray_all_hits(vertices,faces,triangles,origin3,dir,hits);
            std::cout<<hits.size()<<' ';
            for(auto &h:hits)
                std::cout<<h.id<<' '<<std::hex<<std::bit_cast<uint32_t>(h.t)<<' '<<std::bit_cast<uint32_t>(h.u)<<' '<<std::bit_cast<uint32_t>(h.v)<<std::dec<<' ';
            for(auto &v:vertices)v*=0.000001;
            auto hull=Geometry::convex_hull(vertices);
            std::vector<Vec2d> xy;
            std::cout<<hull.size()<<' ';
            for(auto &v:hull){xy.push_back(v.head<2>());for(int j=0;j<3;j++)emit(v[j]);}
            auto chains=Geometry::decompose_convex_polygon_top_bottom(xy);
            std::cout<<Geometry::inside_convex_polygon(chains,Vec2d(query.x()*0.000001,query.y()*0.000001))<<' ';
        }
        std::cout << "end";
        std::cout << '\n';
    }
}
