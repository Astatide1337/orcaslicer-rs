use orca_geometry::*;
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str, extended: bool) -> String {
    let mut words = row.split_whitespace();
    let scale = if words.next() == Some("1") {
        Scale::Large
    } else {
        Scale::Standard
    };
    let angle: f64 = words.next().unwrap().parse().unwrap();
    let mut next = || words.next().unwrap().parse().unwrap();
    let mut point = || Point3::new(next(), next(), next());
    let [x, y, z, w] = std::array::from_fn(|_| point());
    let [a, b, c, d] = [x, y, z, w].map(Point3::xy);
    let mut l = Line::new(a, b);
    let m = Line::new(c, d);
    let r = Line3::new(x, y);
    let mut out = String::new();
    macro_rules! emit {
        ($v:expr) => {
            write!(out, "{} ", $v).unwrap()
        };
    }
    macro_rules! bits {
        ($v:expr) => {
            write!(out, "{:x} ", $v.to_bits()).unwrap()
        };
    }
    macro_rules! xy {
        ($v:expr) => {{
            let p = $v;
            emit!(p.x);
            emit!(p.y)
        }};
    }
    macro_rules! xyz {
        ($v:expr) => {{
            let q = $v;
            xy!(q);
            emit!(q.z)
        }};
    }
    bits!(scale.scaled_epsilon());
    xy!(Point::new_scale(scale, angle, -angle));
    emit!(scale.scaled_f32(angle as f32));
    emit!(fast_round_up(angle));
    bits!(scale.unscaled(a.x));
    xy!(a.rotated(angle));
    xy!(a.rotated_about(angle, c));
    xyz!(x.rotated_about(angle, z));
    bits!(c.ccw(a, b));
    bits!(c.ccw_angle(a, b));
    emit!(orient(a, b, c));
    emit!(cross_sign(a, b));
    emit!(compare_rationals(a.x, a.y, b.x, b.y));
    emit!(c.nearest_point_index(&[a, b, d]).unwrap());
    xy!(c.projection_onto(l));
    xyz!(z.projection_onto(r));
    bits!(r.length());
    bits!(l.length());
    bits!(l.orientation());
    bits!(l.direction());
    bits!(l.perp_distance_to(c));
    for infinite in [false, true] {
        let (dist, p) = l.closest(c, infinite);
        bits!(dist);
        xy!(p)
    }
    for hit in [l.intersection(m), l.intersection_infinite(m)] {
        if let Some(p) = hit {
            xy!(p)
        } else {
            emit!("-")
        }
    }
    emit!(l.parallel_to(m) as u8);
    emit!(l.perpendicular_to(m) as u8);
    l.extend(angle);
    xy!(l.a);
    xy!(l.b);
    let small = |p: Point| Point::new(p.x % 500000000, p.y % 500000000);
    let ring = [a, b, c, d].map(small).to_vec();
    let query = small(d + Point::new(x.z, y.z));
    let mut poly = Polygon::new(ring.clone());
    let mut path = Polyline::new(ring);
    bits!(path.length());
    bits!(poly.length());
    bits!(poly.area());
    if let Some(p) = poly.centroid() {
        xy!(p)
    }
    xy!(poly.point_projection(query));
    xy!(path.projection(query).unwrap());
    emit!(poly.contains(query, true) as u8);
    emit!(poly.contains(query, false) as u8);
    let probe = Line::new(query, Point::default());
    for hit in [poly.intersection(probe), poly.first_intersection(probe)] {
        if let Some(p) = hit {
            xy!(p)
        } else {
            emit!("-")
        }
    }
    macro_rules! dump {
        ($v:expr) => {{
            let pts = &$v;
            emit!(pts.len());
            for pt in pts {
                xy!(pt)
            }
        }};
    }
    dump!(poly.intersections(probe).collect::<Vec<_>>());
    let hole = Polygon::new(vec![
        Point::new(-1, -1),
        Point::new(-1, 1),
        Point::new(1, 1),
        Point::new(1, -1),
    ]);
    let ex = ExPolygon {
        contour: poly.clone(),
        holes: vec![hole],
    };
    bits!(ex.area());
    xy!(ex.point_projection(query));
    emit!(ex.is_valid() as u8);
    emit!(ex.contains(query, true) as u8);
    emit!(ex.contains(query, false) as u8);
    poly.rotate(angle, query);
    dump!(poly.points);
    poly.douglas_peucker(angle.abs());
    dump!(poly.points);
    path.simplify(angle.abs());
    dump!(path.points);
    path.clip_end(angle.abs());
    dump!(path.points);
    let bounds = BoundingBox::from_points(&ex.contour.points, false);
    emit!(bounds.defined as u8);
    emit!(bounds.contains(query) as u8);
    xy!(bounds.min);
    xy!(bounds.max);
    xy!(bounds.center());
    bits!(bounds.area());
    bits!(bounds.radius());
    let turned = bounds.rotated(angle, Some(query));
    xy!(turned.min);
    xy!(turned.max);
    let kind = SurfaceType::ALL[(a.x % 10).unsigned_abs() as usize];
    emit!(kind.is_internal() as u8);
    emit!(kind.is_solid() as u8);
    emit!(kind.is_bridge() as u8);
    let ring = ex.contour.points;
    dump!(convex_hull(ring.clone()).points);
    if let Some(circle) = Circle::through(ring[0], ring[1], ring[2], 1e12, scale) {
        xy!(circle.center);
        bits!(circle.radius);
        xy!(circle.closest_point(query));
        bits!(circle.polar_radians(query));
    } else {
        emit!("-")
    }
    bits!(rad2deg_dir(angle));
    let t = assemble_transform(
        [1., 2., 3.],
        [angle, a.x as f64 / 1e8, b.y as f64 / 1e8],
        [1.25, 2.5, 3.75],
        [if scale == Scale::Large { -1. } else { 1. }, 1., 1.],
    );
    for v in t
        .matrix
        .into_iter()
        .flatten()
        .chain(t.extract_euler_angles())
    {
        bits!(v)
    }
    let mut cloud = ring.clone();
    for i in 0..12 {
        cloud.push(Line::new(cloud[i], cloud[i + 1]).midpoint())
    }
    let vec2 = |p: Point| [p.x as f64, p.y as f64];
    let cloud = cloud.into_iter().map(vec2).collect::<Vec<_>>();
    let origin = vec2(query);
    let kd = KDTreeIndirect::new(&cloud);
    macro_rules! ids {
        ($v:expr) => {{
            let list = $v;
            emit!(list.len());
            for id in list {
                emit!(id)
            }
        }};
    }
    ids!(
        kd.closest::<3>(origin, |_| true)
            .map(|i| i.unwrap_or(usize::MAX))
    );
    ids!(kd.nearby(origin, 1e8));
    ids!(kd.nearby(origin, 2e9));
    let lines = cloud
        .windows(2)
        .map(|p| Linef::new(p[0], p[1]))
        .collect::<Vec<_>>();
    let tree = AabbTreeLines::new(&lines);
    let (i, dist, nearest) = tree.closest(origin, f64::INFINITY).unwrap();
    bits!(dist);
    emit!(i);
    bits!(nearest[0]);
    bits!(nearest[1]);
    ids!(tree.all_in_radius_squared(origin, 1e16));
    let diagonal = Line::new(ring[0], ring[2]);
    let grid = EdgeGrid::new(&[ring], 100000000, false).unwrap();
    let (rows, cols) = grid.dimensions();
    emit!(rows);
    emit!(cols);
    for (row, col) in grid.cells_on_line(diagonal) {
        emit!(row);
        emit!(col);
        let cell = grid.cell(row, col).unwrap();
        emit!(cell.len());
        for &(_, segment) in cell {
            emit!(segment)
        }
    }
    let mut object = t;
    if scale == Scale::Large {
        object.matrix[0][1] += 0.125
    }
    let decomposition = object.decompose().unwrap();
    let angles = decomposition.angles();
    let mirror = decomposition.mirror();
    for i in 0..3 {
        for j in 0..3 {
            bits!(decomposition.rotation[i][j]);
            let s = decomposition.scale[i][j];
            bits!(if i == j { s.abs() } else { s });
        }
        bits!(mirror[i]);
        bits!(angles[i]);
    }
    let mut three = Polyline3::new(vec![x, y, z, w]);
    macro_rules! dump3 {
        ($v:expr) => {{
            let ps = &$v;
            emit!(ps.len());
            for pt in ps {
                xyz!(pt)
            }
        }};
    }
    bits!(three.length());
    for (before, after) in [
        three.split_at_length(three.length() * 0.37, scale).unwrap(),
        three.split_at(query).unwrap(),
    ] {
        dump3!(before.points);
        dump3!(after.points)
    }
    three.simplify(angle.abs());
    three.clip_end(angle.abs());
    dump3!(three.points);
    let pl = Polyline::new([a, b, c, d].map(small).to_vec());
    for (before, after) in [
        pl.split_at_length(pl.length() * 0.37, scale).unwrap(),
        pl.split_at(query).unwrap(),
    ] {
        dump!(before.points);
        dump!(after.points)
    }
    dump!(pl.equally_spaced_points(2e8));
    emit!(pl.is_straight() as u8);
    let mut thick = ThickPolyline {
        path: pl,
        width: vec![1., 2., 3., 4., 5., 6., 7., 1.],
        endpoints: [false; 2],
    };
    thick.path.points.push(small(a));
    thick.start_at_index(2);
    thick.reverse();
    dump!(thick.path.points);
    for (_, widths) in thick.thicklines() {
        bits!(widths[0]);
        bits!(widths[1])
    }
    if let Some(hit) = grid.closest_point_signed_distance(query, 250000000) {
        emit!(hit.contour);
        emit!(hit.segment);
        bits!(hit.distance);
        bits!(hit.t)
    } else {
        emit!("-")
    }
    let vertices = [x, y, z, w].map(|p| [p.x as f64, p.y as f64, p.z as f64]);
    let bb = BoundingBoxf3::from_points(&vertices).unwrap();
    let moved = bb.transformed(object);
    for i in 0..3 {
        bits!(moved.min[i]);
        bits!(moved.max[i])
    }
    bits!(bb.radius());
    let four = [angle, a.x as f64 / 1e8, b.y as f64 / 1e8, 1.];
    bits!(norm_squared4(four));
    bits!(norm_squared4_f32(four.map(|v| v as f32)));
    let applied = object.transform_point(vertices[0]);
    let appliedf = object.transform_point_f32(vertices[0].map(|v| v as f32));
    for i in 0..3 {
        bits!(applied[i]);
        bits!(appliedf[i])
    }
    let ex = ExPolygon {
        contour: Polygon::new([a, b, c, d].map(small).to_vec()),
        ..ex
    };
    let mut cp = ex.contour.clone();
    dump!(cp.angle_points(0., true));
    dump!(cp.angle_points(std::f64::consts::FRAC_PI_2, false));
    emit!(cp.is_convex() as u8);
    emit!(has_duplicate_points(std::slice::from_ref(&ex)) as u8);
    let ext = ex.extents_rotated(angle);
    xy!(ext.min);
    xy!(ext.max);
    emit!(ext.defined as u8);
    dump!(cp.transformed(object).points);
    cp.densify(2e8);
    dump!(cp.points);
    cp.remove_collinear(scale);
    dump!(cp.points);
    cp = ex.contour;
    emit!(cp.remove_sticks() as u8);
    dump!(cp.points);
    emit!(cp.remove_same_neighbor() as u8);
    dump!(cp.points);
    let mut lookup = ClosestPointInRadiusLookup::new(200000000);
    let point = |i: usize| Point::new(cloud[i][0] as Coord, cloud[i][1] as Coord);
    for i in 0..cloud.len() {
        lookup.insert(i, point(i))
    }
    let all = lookup.find_all(query).collect::<Vec<_>>();
    emit!(all.len());
    for (i, d) in all {
        emit!(i);
        bits!(d)
    }
    lookup.erase(1, point(1));
    if let Some((i, d)) = lookup.find(query) {
        emit!(i);
        bits!(d)
    } else {
        emit!("-")
    }
    emit!(tree.point_outside_closed_contours(origin));
    let hits = tree.intersections(Linef::new(origin, [0., 0.]));
    emit!(hits.len());
    for ([x, y], i) in hits {
        bits!(x);
        bits!(y);
        emit!(i)
    }
    let ring = [a, b, c, d].map(small);
    if !has_duplicate_successive_points(&ring, false)
        && let Some(circle) = Circle::fit(&ring, 1e12, 2e8, scale)
    {
        xy!(circle.center);
        bits!(circle.radius)
    } else {
        emit!("-")
    }
    let mut grid = grid;
    grid.calculate_sdf();
    bits!(grid.signed_distance_bilinear(query).unwrap());
    let loops = grid.contours_simplified(16, scale == Scale::Large);
    emit!(loops.len());
    for l in loops {
        dump!(l.points)
    }
    let edges = grid.intersecting_edges();
    emit!(edges.len());
    for ((_, a), (_, b)) in edges {
        emit!(a);
        emit!(b)
    }
    let triangles =
        AabbTreeTriangles::new(&vertices, &[[0, 1, 2], [0, 2, 3], [0, 3, 1], [1, 3, 2]], 0.)
            .unwrap();
    let origin3 = [query.x as f64, query.y as f64, angle];
    let dir = std::array::from_fn(|i| {
        0.25 * (vertices[0][i] + vertices[1][i] + vertices[2][i] + vertices[3][i]) - origin3[i]
    });
    if let Some(hit) = triangles.first_hit(origin3, dir, 1e-6) {
        emit!(hit.face);
        bits!(hit.t);
        bits!(hit.u);
        bits!(hit.v)
    } else {
        emit!("-")
    }
    if let Some((i, d, p)) = triangles.closest(origin3, f64::INFINITY) {
        bits!(d);
        emit!(i);
        for x in p {
            bits!(x)
        }
    } else {
        emit!("-")
    }
    if extended {
        let hits = triangles.all_hits(origin3, dir, 1e-6);
        emit!(hits.len());
        for h in hits {
            emit!(h.face);
            bits!(h.t);
            bits!(h.u);
            bits!(h.v)
        }
        let hull = convex_hull_xy(vertices.map(|v| v.map(|x| x * 1e-6)).to_vec(), scale);
        emit!(hull.len());
        let mut xy = Vec::new();
        for v in hull {
            xy.push([v[0], v[1]]);
            for x in v {
                bits!(x)
            }
        }
        emit!(u8::from(
            ConvexChains::new(&xy).contains([query.x as f64 * 1e-6, query.y as f64 * 1e-6])
        ));
    }
    out.push_str("end");
    out
}
fn main() {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row.unwrap(), true))
    }
}
#[test]
fn upstream() {
    let result = include_str!("../../../oracle/geometry/cases.txt")
        .lines()
        .enumerate()
        .map(|(i, r)| replay(r, i < 16))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    assert_eq!(
        result,
        include_str!("../../../oracle/geometry/expected.txt")
    );
}
