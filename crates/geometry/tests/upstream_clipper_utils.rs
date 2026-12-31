//! Scenarios from the pinned tests/libslic3r/test_clipper_utils.cpp.

use orca_geometry::*;

const S: Scale = Scale::Standard;

fn p(x: i64, y: i64) -> Point {
    Point::new(x, y)
}
fn pts(points: &[(i64, i64)]) -> Vec<Point> {
    points.iter().map(|&(x, y)| p(x, y)).collect()
}
fn poly(points: &[(i64, i64)]) -> Polygon {
    Polygon::new(pts(points))
}
fn line(points: &[(i64, i64)]) -> Polyline {
    Polyline::new(pts(points))
}
fn ex(contour: &[(i64, i64)], holes: &[&[(i64, i64)]]) -> ExPolygon {
    ExPolygon { contour: poly(contour), holes: holes.iter().map(|h| poly(h)).collect() }
}
fn area_ex(e: &[ExPolygon]) -> f64 {
    e.iter().map(ExPolygon::area).sum()
}
fn area_of(polygons: &[Polygon]) -> f64 {
    polygons.iter().map(Polygon::area).sum()
}
fn close_to(a: f64, b: f64, relative: f64) -> bool {
    (a - b).abs() <= relative * a.abs().max(b.abs())
}

/// Clipper may start an output polygon at any of its vertices.
fn start_at_min(mut polygon: Polygon) -> Polygon {
    let at = (0..polygon.points.len()).min_by_key(|&i| (polygon.points[i].x, polygon.points[i].y)).unwrap();
    polygon.points.rotate_left(at);
    polygon
}
fn starts(polygons: Vec<Polygon>) -> Vec<Polygon> {
    polygons.into_iter().map(start_at_min).collect()
}
fn starts_ex(expolygons: Vec<ExPolygon>) -> Vec<ExPolygon> {
    expolygons.into_iter().map(|e| ExPolygon { contour: start_at_min(e.contour), holes: starts(e.holes) }).collect()
}

#[test]
fn operations_from_clipper_t() {
    let square = poly(&[(200, 100), (200, 200), (100, 200), (100, 100)]);
    let hole = poly(&[(160, 140), (140, 140), (140, 160), (160, 160)]);
    let with_hole = ExPolygon { contour: square.clone(), holes: vec![hole.clone()] };

    let expected = vec![
        poly(&[(205, 205), (95, 205), (95, 95), (205, 95)]),
        poly(&[(155, 145), (145, 145), (145, 155), (155, 155)]),
    ];
    assert_eq!(starts(offset(&with_hole, 5., Join::MITER)), starts(expected));
    let expected =
        vec![ex(&[(205, 205), (95, 205), (95, 95), (205, 95)], &[&[(145, 145), (145, 155), (155, 155), (155, 145)]])];
    assert_eq!(starts_ex(offset_ex(&with_hole, 5., Join::MITER)), starts_ex(expected));
    let expected =
        vec![ex(&[(203, 203), (97, 203), (97, 97), (203, 97)], &[&[(143, 143), (143, 157), (157, 157), (157, 143)]])];
    assert_eq!(starts_ex(offset2_ex(&vec![with_hole.clone()], 5., -2., Join::MITER)), starts_ex(expected));

    let large = ex(
        &[(20000000, 20000000), (0, 20000000), (0, 0), (20000000, 0)],
        &[&[(5000000, 15000000), (15000000, 15000000), (15000000, 5000000), (5000000, 5000000)]],
    );
    let result = offset2_ex(&vec![large.clone()], -1., 1., Join::MITER);
    assert_eq!(result.len(), 1);
    assert_eq!(large.area(), result[0].area());

    let result = diff_ex(&vec![square.clone()], &vec![hole.clone()]);
    assert_eq!(result.len(), 1);
    assert_eq!(with_hole.area(), result[0].area());

    let polyline = line(&[(50, 150), (300, 150)]);
    let both = vec![square, hole];
    let result = intersection_pl(&polyline, &both);
    assert_eq!(result.iter().map(Polyline::length).collect::<Vec<_>>(), [40., 40.]);
    let result = diff_pl(&polyline, &both);
    assert_eq!(result.len(), 3);
    for length in [50., 100., 20.] {
        assert_eq!(result.iter().filter(|l| l.length() == length).count(), 1, "{length}");
    }
}

#[test]
fn clipper_bugs() {
    // Clipper bug #96 / Slic3r issue #2028
    let subject = line(&[
        (44735000, 31936670),
        (55270000, 31936670),
        (55270000, 25270000),
        (74730000, 25270000),
        (74730000, 44730000),
        (68063296, 44730000),
        (68063296, 55270000),
        (74730000, 55270000),
        (74730000, 74730000),
        (55270000, 74730000),
        (55270000, 68063296),
        (44730000, 68063296),
        (44730000, 74730000),
        (25270000, 74730000),
        (25270000, 55270000),
        (31936670, 55270000),
        (31936670, 44730000),
        (25270000, 44730000),
        (25270000, 25270000),
        (44730000, 25270000),
        (44730000, 31936670),
    ]);
    let clip = poly(&[(75200000, 45200000), (54800000, 45200000), (54800000, 24800000), (75200000, 24800000)]);
    assert_eq!(intersection_pl(&subject, &vec![clip]).len(), 1);

    // #122
    let subject = line(&[(1975, 1975), (25, 1975), (25, 25), (1975, 25), (1975, 1975)]);
    let clip = vec![
        poly(&[(2025, 2025), (-25, 2025), (-25, -25), (2025, -25)]),
        poly(&[(525, 525), (525, 1475), (1475, 1475), (1475, 525)]),
    ];
    let result = intersection_pl(&subject, &clip);
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].points.len(), 5);

    // #126
    let subject = line(&[
        (200000, 19799999),
        (200000, 200000),
        (24304692, 200000),
        (15102879, 17506106),
        (13883200, 19799999),
        (200000, 19799999),
    ]);
    let clip = poly(&[
        (15257205, 18493894),
        (14350057, 20200000),
        (-200000, 20200000),
        (-200000, -200000),
        (25196917, -200000),
    ]);
    let result = intersection_pl(&subject, &vec![clip]);
    assert_eq!(result.len(), 1);
    assert!(close_to(result[0].length(), subject.length(), 1e-5));
}

#[test]
fn operations_from_t_clipper_t() {
    let square = poly(&[(10, 10), (20, 10), (20, 20), (10, 20)]);
    let square2 = poly(&[(5, 12), (25, 12), (25, 18), (5, 18)]);
    let hole = poly(&[(14, 14), (14, 16), (16, 16), (16, 14)]);
    let result = intersection_ex(&vec![square.clone(), hole], &vec![square2]);
    let expected = ex(&[(20, 18), (10, 18), (10, 12), (20, 12)], &[&[(14, 16), (16, 16), (16, 14), (14, 14)]]);
    assert_eq!(result.len(), 1);
    assert!(close_to(result[0].area(), expected.area(), 1e-5));

    let square = poly(&[(0, 0), (40, 0), (40, 40), (0, 40)]);
    let square2 = poly(&[(10, 10), (30, 10), (30, 30), (10, 30)]);
    let hole = poly(&[(15, 15), (15, 25), (25, 25), (25, 15)]);
    let result = union_ex(&vec![square.clone(), square2.clone(), hole.clone()]);
    assert_eq!(result, [ex(&[(40, 40), (0, 40), (0, 0), (40, 0)], &[])]);
    let result = diff_ex(&vec![square, square2], &vec![hole]);
    let expected = ex(&[(40, 40), (0, 40), (0, 0), (40, 0)], &[&[(15, 25), (25, 25), (25, 15), (15, 15)]]);
    assert_eq!(result.len(), 1);
    assert!(close_to(result[0].area(), expected.area(), 1e-5));

    let outline = line(&[(10, 10), (20, 10), (20, 20), (10, 20), (10, 10)]);
    let result = diff_pl(&outline, &Vec::<Polygon>::new());
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].points.len(), outline.points.len());
}

#[test]
fn top_level_expolygons_of_an_even_odd_union() {
    let unit = S.scaled(1.);
    let unitbox = poly(&[(0, 0), (unit, 0), (unit, unit), (0, unit)]);
    let mut frame = unitbox.clone();
    frame.scale(20., 10.);
    let mut hole_left = unitbox.clone();
    hole_left.scale(8., 8.);
    hole_left.translate(p(unit, unit));
    hole_left.points.reverse();
    let mut hole_right = hole_left.clone();
    hole_right.translate(p(unit * 10, 0));
    let mut inner_left = unitbox;
    inner_left.scale(4., 4.);
    inner_left.translate(p(unit * 3, unit * 3));
    let mut inner_right = inner_left.clone();
    inner_right.translate(p(unit * 10, 0));

    let all = vec![frame, hole_left, hole_right, inner_left, inner_right];
    let reference: Vec<ExPolygon> =
        union(&all).into_iter().map(|contour| ExPolygon { contour, holes: vec![] }).collect();
    let area_sum = area_of(&all);
    assert!(area_sum > 0.);
    let (top, nested) = top_level_expolygons(&reference);
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].holes.len(), 2);
    assert_eq!(nested.len(), 2);
    assert!(close_to(area_sum, area_ex(&top) + area_ex(&nested), 1e-5));
}

/// Rings rotated to start at their lowest point and sorted.
fn canonical_rings(expolygons: &[ExPolygon]) -> Vec<Vec<(i64, i64)>> {
    let mut rings: Vec<Vec<(i64, i64)>> = expolygons
        .iter()
        .flat_map(ExPolygon::contours)
        .filter(|r| !r.points.is_empty())
        .map(|r| start_at_min(r.clone()).points.iter().map(|p| (p.x, p.y)).collect())
        .collect();
    rings.sort();
    rings
}
fn same_rings(a: &[ExPolygon], b: &[ExPolygon], tolerance: i64) -> bool {
    let (a, b) = (canonical_rings(a), canonical_rings(b));
    a.len() == b.len()
        && a.iter().zip(&b).all(|(x, y)| {
            x.len() == y.len()
                && x.iter().zip(y).all(|(u, v)| (u.0 - v.0).abs() <= tolerance && (u.1 - v.1).abs() <= tolerance)
        })
}

#[test]
fn tiled_diff_and_intersection_match_the_plain_calls() {
    let (n, cell, side, frame) = (40, S.scaled(2.), S.scaled(1.5), S.scaled(0.3));
    let mut subject = vec![];
    for y in 0..n {
        for x in 0..n {
            let (ox, oy) = (x * cell, y * cell);
            subject.push(ex(
                &[(ox, oy), (ox + side, oy), (ox + side, oy + side), (ox, oy + side)],
                &[&[
                    (ox + frame, oy + frame),
                    (ox + frame, oy + side - frame),
                    (ox + side - frame, oy + side - frame),
                    (ox + side - frame, oy + frame),
                ]],
            ));
        }
    }
    let span = n * cell;
    let mut clip: Vec<Polygon> = (0..8)
        .map(|i| {
            let y0 = i * span / 8;
            let y1 = y0 + S.scaled(0.9);
            poly(&[(-cell, y0), (span, y0 + cell * 3), (span, y1 + cell * 3), (-cell, y1)])
        })
        .collect();
    let (low, high) = (span / 4, 3 * span / 4);
    clip.push(poly(&[(low, low), (high, low), (high, high), (low, high)]));
    for i in 0..4 {
        let (x, y) = (low + S.scaled(3.1) + i * S.scaled(9.7), low + S.scaled(5.3));
        let (w, h) = (S.scaled(5.), S.scaled(20.));
        clip.push(poly(&[(x, y), (x, y + h), (x + w, y + h), (x + w, y)]));
    }
    assert!(tile_expolygons(&subject, 32).len() > 1);
    for safety in [Safety::None, Safety::Offset] {
        // A tile unites fewer clip polygons, so a crossing may round one unit differently.
        let tolerance = i64::from(safety == Safety::Offset);
        let plain = diff_ex_with(&subject, &clip, safety);
        let tiled = diff_ex_by_piece(&subject, &clip, safety, S);
        assert!(area_ex(&plain) > 0.);
        assert!(same_rings(&tiled, &plain, tolerance), "difference {safety:?}");
        let plain = intersection_ex_with(&subject, &clip, safety);
        let tiled = intersection_ex_by_piece(&subject, &clip, safety, S);
        assert!(area_ex(&plain) > 0.);
        assert!(same_rings(&tiled, &plain, tolerance), "intersection {safety:?}");
    }
}

fn scaled_point(x: f64, y: f64) -> Point {
    p(S.scaled(x), S.scaled(y))
}
fn rectangle(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon {
    Polygon::new(vec![scaled_point(x0, y0), scaled_point(x1, y0), scaled_point(x1, y1), scaled_point(x0, y1)])
}
/// A rectangle whose sides are sawteeth 12 µm deep, as the slices of a relief are.
fn sawtooth(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon {
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    let mut out = vec![];
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let norm = f64::hypot(dx, dy);
        let outward = (dy / norm, -dx / norm);
        let teeth = (norm / 0.024).round() as i32;
        for t in 0..teeth {
            let along = |s: f64| (a.0 + dx * s, a.1 + dy * s);
            let q = along(f64::from(t) / f64::from(teeth));
            out.push(scaled_point(q.0, q.1));
            let q = along((f64::from(t) + 0.5) / f64::from(teeth));
            out.push(scaled_point(q.0 + 0.012 * outward.0, q.1 + 0.012 * outward.1));
        }
    }
    Polygon::new(out)
}
fn expand(polygons: &[Polygon], delta: f32) -> Vec<Polygon> {
    offset(polygons, delta, Join::MITER)
}
fn shrink(polygons: &[Polygon], delta: f32) -> Vec<Polygon> {
    offset(polygons, -delta, Join::MITER)
}
fn expanded_diff(subject: &[Polygon], clip: &[Polygon], delta: f32) -> Vec<Polygon> {
    diff(subject, &expand(clip, delta))
}
fn coarse_covers(subject: &[Polygon], coarse: &[Polygon], delta: f32) -> bool {
    let round = Join::new(JoinType::Round, 0.01 * f64::from(delta));
    diff(subject, &offset(coarse, 0.7 * delta, round)).is_empty()
}
fn reversed(mut polygon: Polygon) -> Polygon {
    polygon.points.reverse();
    polygon
}

/// `std::mt19937`, so that the random cases are the upstream ones.
struct Mt19937([u32; 624], usize);
impl Mt19937 {
    fn new(seed: u32) -> Self {
        let mut state = [seed; 624];
        for i in 1..624 {
            state[i] = 1812433253u32.wrapping_mul(state[i - 1] ^ (state[i - 1] >> 30)).wrapping_add(i as u32);
        }
        Self(state, 624)
    }
    fn next(&mut self) -> u32 {
        if self.1 == 624 {
            for i in 0..624 {
                let y = (self.0[i] & 0x8000_0000) | (self.0[(i + 1) % 624] & 0x7fff_ffff);
                self.0[i] = self.0[(i + 397) % 624] ^ (y >> 1) ^ (0x9908_b0df * (y & 1));
            }
            self.1 = 0;
        }
        let mut y = self.0[self.1];
        self.1 += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }
    fn uniform(&mut self, from: f64, to: f64) -> f64 {
        from + (to - from) * f64::from(self.next()) / f64::from(u32::MAX)
    }
}

#[test]
fn subtracting_a_far_expansion_matches_diff_with_expand() {
    let spacing = S.scaled(0.45) as f32;
    for delta in [2. * spacing, 4. * spacing] {
        let check_covered = |solids: &[Polygon], subject: &[Polygon]| {
            assert!(expanded_diff(subject, solids, delta).is_empty());
            assert!(diff_expanded(subject, solids, delta).is_empty());
        };
        let check_same = |solids: &[Polygon], subject: &[Polygon]| {
            let expected = expanded_diff(subject, solids, delta);
            assert!(!expected.is_empty());
            assert_eq!(diff_expanded(subject, solids, delta), expected);
        };
        let tolerance = f64::from(delta) / 8.;

        // a crack between solids shrunk apart is covered
        let solids = shrink(&[rectangle(0., 0., 10., 10.), rectangle(10., 0., 20., 10.)], spacing);
        let subject = vec![rectangle(2., 2., 18., 8.)];
        assert!(!diff(&subject, &solids).is_empty());
        assert!(coarse_covers(&subject, &polygons_simplify(&solids, tolerance), delta));
        check_covered(&solids, &subject);

        let solids = shrink(&[sawtooth(0., 0., 10., 10.), sawtooth(10., 0., 20., 10.)], spacing);
        assert!(!diff(&subject, &solids).is_empty());
        if delta > 3. * spacing {
            assert!(coarse_covers(&subject, &polygons_simplify(&solids, tolerance), delta));
        }
        check_covered(&solids, &subject);

        // strips too thin to survive the shrink
        let strips = [
            rectangle(0., 0., 10., 10.),
            rectangle(10., 0., 10.6, 10.),
            rectangle(11.2, 0., 11.8, 10.),
            rectangle(12.4, 0., 13., 10.),
        ];
        check_same(&shrink(&strips, spacing), &[rectangle(1., 1., 14., 9.)]);

        // a hole wider than the expansion
        let solids = [rectangle(0., 0., 20., 20.), reversed(rectangle(5., 5., 15., 15.))];
        check_same(&solids, &[rectangle(2., 2., 18., 18.)]);

        // a hole that simplification removes
        let hole = reversed(rectangle(5., 9.975, 10., 10.025));
        assert!(polygons_simplify(std::slice::from_ref(&hole), tolerance).is_empty());
        check_covered(&[rectangle(0., 0., 20., 20.), hole], &[rectangle(2., 2., 18., 18.)]);

        // a thin C that simplification would turn into a hole
        let scale = tolerance / S.scale(0.5);
        let arc = |radius: f64, n: u32| -> Vec<Point> {
            (0..n)
                .map(|i| {
                    let a = 0.05 + (2. * std::f64::consts::PI - 0.1) * f64::from(i) / f64::from(n - 1);
                    p((radius * a.cos()).round() as i64, (radius * a.sin()).round() as i64)
                })
                .collect()
        };
        let mut points = arc((scale * S.scale(10.)).round() + (scale * S.scale(0.1)).round(), 3200);
        points.extend(arc((scale * S.scale(10.)).round(), 2500).into_iter().rev());
        points.rotate_left(4500);
        let c = Polygon::new(points);
        assert!(c.is_counter_clockwise());
        assert!(area_of(&polygons_simplify(std::slice::from_ref(&c), tolerance)) < 0.);
        let x = (-scale * S.scale(10.05)) as i64;
        let half = (scale * S.scale(0.2)) as i64;
        let subject = vec![poly(&[(x - half, -half), (x + half, -half), (x + half, half), (x - half, half)])];
        assert!(coarse_covers(&subject, std::slice::from_ref(&c), delta));
        check_covered(std::slice::from_ref(&c), &subject);

        // a path that simplifies into several contours and holes keeps its sign
        let (radius, width) = (S.scale(5.), S.scale(1.));
        let pitch = width + S.scale(0.02);
        let band_end = 2. * std::f64::consts::PI + 1.;
        let end = band_end + 2.;
        let n = 6000;
        let (mut outer, mut inner) = (vec![], vec![]);
        for i in 0..n {
            let t = end * f64::from(i) / f64::from(n - 1);
            let centre = radius + pitch * t / (2. * std::f64::consts::PI);
            let half = if t <= band_end { width / 2. } else { S.scale(0.02) };
            let at = |r: f64| p((r * t.cos()).round() as i64, (r * t.sin()).round() as i64);
            outer.push(at(centre + half));
            inner.push(at(centre - half));
        }
        outer.extend(inner.into_iter().rev());
        let band = Polygon::new(outer);
        assert!(band.is_counter_clockwise());
        let mut closed = band.points.clone();
        closed.push(band.points[0]);
        let mut path = douglas_peucker(&closed, tolerance);
        path.pop();
        let simplified = polygons_simplify(std::slice::from_ref(&band), tolerance);
        let contours = simplified.iter().filter(|p| p.is_counter_clockwise()).count();
        assert!(contours >= 2);
        assert!(simplified.len() - contours >= 1);
        assert_eq!(area_of(&simplified) > 0., Polygon::new(path).area() > 0.);
        let subject = vec![rectangle(-8., -8., 8., 8.)];
        assert_eq!(
            diff_expanded(&subject, std::slice::from_ref(&band), delta),
            expanded_diff(&subject, std::slice::from_ref(&band), delta)
        );

        // random solids
        let (mut empty, mut unsupported) = (0, 0);
        for seed in 1..=24 {
            let mut rng = Mt19937::new(seed);
            let mut solids = vec![];
            for _ in 0..6 {
                let (x, y) = (rng.uniform(0., 40.), rng.uniform(0., 40.));
                // GCC evaluates the arguments of a call from the last one.
                let height = rng.uniform(0.3, 12.);
                let width = rng.uniform(0.3, 12.);
                solids.push(rectangle(x, y, x + width, y + height));
            }
            for _ in 0..2 {
                let y = rng.uniform(5., 45.);
                let x = rng.uniform(5., 45.);
                let r = rng.uniform(2., 8.);
                let r_hole = r * rng.uniform(0.3, 0.7);
                let (mut ring, mut hole) = (vec![], vec![]);
                for k in 0..96 {
                    let a = 2. * std::f64::consts::PI * f64::from(k) / 96.;
                    let at = |r: f64| scaled_point(x + r * a.cos(), y + r * a.sin());
                    ring.push(at(r * rng.uniform(0.97, 1.03)));
                    hole.push(at(r_hole * rng.uniform(0.97, 1.03)));
                }
                hole.reverse();
                solids.push(Polygon::new(ring));
                solids.push(Polygon::new(hole));
            }
            let mut covered = solids.clone();
            if seed % 2 == 0 {
                let (x, y) = (rng.uniform(0., 40.), rng.uniform(0., 40.));
                let height = rng.uniform(2., 10.);
                let width = rng.uniform(2., 10.);
                covered.push(rectangle(x, y, x + width, y + height));
            }
            let subject = shrink(&union(&covered), spacing);
            let shrunk = shrink(&solids, spacing);
            let expected = expanded_diff(&subject, &shrunk, delta);
            assert_eq!(diff_expanded(&subject, &shrunk, delta), expected, "seed {seed}");
            if expected.is_empty() {
                empty += 1;
            } else {
                unsupported += 1;
            }
        }
        assert!(empty > 0 && unsupported > 0, "{empty} {unsupported}");
    }
}

fn misnesting_subject() -> Vec<Polygon> {
    vec![
        poly(&[
            (23000000, 31000000),
            (7500000, 25900000),
            (200000, 26450004),
            (0, 26450004),
            (0, 26550004),
            (-100000, 26550004),
            (-300000, 26600000),
            (13000000, 0),
        ]),
        poly(&[(10200000, 24250000), (10500000, 24250000), (9800000, 24000000)]),
        poly(&[(4500000, 22500000), (5000000, 22000000), (4000000, 22000000)]),
    ]
}
fn misnesting_clip() -> Vec<Polygon> {
    vec![
        poly(&[(0, 26550004), (-200000, 26550004), (-200000, 26000000)]),
        poly(&[(0, 26450004), (100000, 26450004), (0, 26000000)]),
        poly(&[(10000000, 24000000), (10199999, 24250000), (10500000, 24250000), (8000000, 26500000)]),
    ]
}
fn misnesting_framed_subject() -> Vec<Polygon> {
    let mut subject = misnesting_subject();
    subject.push(poly(&[(-2000000, -2000000), (25000000, -2000000), (25000000, 33000000), (-2000000, 33000000)]));
    subject.push(poly(&[(-1000000, -1000000), (-1000000, 32000000), (24000000, 32000000), (24000000, -1000000)]));
    subject.push(poly(&[(4400000, 22100000), (4600000, 22100000), (4500000, 22300000)]));
    subject
}
const IN_FRAMED_HOLE: (i64, i64) = (4500000, 22400000);
const IN_FRAMED_ISLAND: (i64, i64) = (4500000, 22150000);

fn check_orientation(expolygons: &[ExPolygon]) {
    for e in expolygons {
        assert!(e.contour.is_counter_clockwise());
        assert!(e.holes.iter().all(|h| !h.is_counter_clockwise()));
    }
}
fn pieces_containing(expolygons: &[ExPolygon], (x, y): (i64, i64)) -> usize {
    expolygons.iter().filter(|e| e.contains(p(x, y), true)).count()
}
/// `diff_ex` whose orientation is right and whose area is that of `diff`.
fn checked_diff(subject: &Vec<Polygon>, clip: &Vec<Polygon>) -> Vec<ExPolygon> {
    let result = diff_ex(subject, clip);
    check_orientation(&result);
    let (a, b) = (area_ex(&result), area_of(&diff(subject, clip)));
    assert!(close_to(a, b, 1e-9), "{a} {b}");
    result
}
fn centroid(polygon: &Polygon) -> (i64, i64) {
    let c = polygon.centroid().unwrap();
    (c.x, c.y)
}

#[test]
fn every_hole_belongs_to_the_expolygon_around_it() {
    let subject = misnesting_subject();
    let hole = subject.last().unwrap().clone();
    assert!(!hole.is_counter_clockwise());
    let result = checked_diff(&subject, &misnesting_clip());
    assert_eq!(pieces_containing(&result, centroid(&hole)), 0);

    let result = checked_diff(&misnesting_framed_subject(), &misnesting_clip());
    assert_eq!(pieces_containing(&result, IN_FRAMED_HOLE), 0);
    assert_eq!(pieces_containing(&result, IN_FRAMED_ISLAND), 1);
}

#[test]
fn a_misplaced_hole_touching_its_contour() {
    let subject = vec![
        poly(&[(1000000, 5000000), (1000000, 4000000), (6000000, 0)]),
        poly(&[(1024999, 4500000), (1100011, 4574998), (1100011, 4450000)]),
    ];
    let clip = vec![
        poly(&[(1500000, 5000000), (1062508, 4612507), (1212486, 4462504)]),
        poly(&[(1100000, 4430000), (1024998, 4500001), (2000000, 3000000)]),
    ];
    let result = checked_diff(&subject, &clip);
    assert_eq!(pieces_containing(&result, centroid(&subject[1])), 0);
}

#[test]
fn a_misplaced_island_is_an_expolygon_of_its_own() {
    let subject = vec![
        poly(&[(5200000, 700000), (0, 5000000), (0, 0)]),
        poly(&[(3100000, 825000), (3250000, 900001), (3250000, 1000000), (4000000, 1500000), (3000000, 500000)]),
    ];
    let clip = vec![
        poly(&[(4500000, 1200000), (4000000, 1000000), (5000000, 800000)]),
        poly(&[
            (3250000, 900001),
            (3250000, 1000000),
            (3000000, 1000000),
            (3500000, 1100000),
            (3100000, 1000000),
            (3183343, 866672),
        ]),
        poly(&[(4000000, 1000000), (4000000, 1000000), (4000000, 1000000)]),
    ];
    let result = checked_diff(&subject, &clip);
    assert_eq!(pieces_containing(&result, (3230000, 1020000)), 1);
}

#[test]
fn nested_islands_keep_their_misplaced_holes() {
    let input: Vec<ExPolygon> = misnesting_framed_subject()
        .into_iter()
        .chain(misnesting_clip())
        .map(|contour| ExPolygon { contour, holes: vec![] })
        .collect();
    let (top, nested) = top_level_expolygons(&input);
    assert_eq!(top.len(), 1);
    check_orientation(&nested);
    assert_eq!(pieces_containing(&nested, IN_FRAMED_HOLE), 0);
    assert_eq!(pieces_containing(&nested, IN_FRAMED_ISLAND), 1);
}

#[test]
fn loops_chained_outside_in_keep_their_nesting() {
    let mut loops = misnesting_subject();
    loops.extend(misnesting_clip());
    let chained = union_pt_chained_outside_in(&loops);
    assert_eq!(chained.len(), 7);
    assert!(chained.iter().all(Polygon::is_counter_clockwise));
    let outline = (0..chained.len()).max_by(|&a, &b| chained[a].area().total_cmp(&chained[b].area())).unwrap();
    assert!(outline + 1 < chained.len());
    assert!(close_to(chained[outline + 1].area(), -misnesting_subject()[2].area(), 1e-5));
}

#[test]
fn a_misplaced_hole_hugging_an_island_or_the_outline() {
    let mut subject = misnesting_subject();
    subject.push(poly(&[
        (4000020, 22000010),
        (4500000, 22150000),
        (4999980, 22000010),
        (4650000, 22160000),
        (4500000, 22499980),
        (4350000, 22160000),
    ]));
    let result = checked_diff(&subject, &misnesting_clip());
    assert_eq!(pieces_containing(&result, (4500000, 22050000)), 0);
    assert_eq!(pieces_containing(&result, (4500000, 22300000)), 1);

    // a concave hole touching the outline at every vertex
    let mut subject = misnesting_subject();
    subject[0].points.extend(pts(&[(7000000, 20000000), (20000000, 22000000)]));
    subject[2] =
        poly(&[(1500002, 22999999), (20333332, 22999999), (19999999, 22000001), (6999998, 20000001), (12999995, 13)]);
    let result = checked_diff(&subject, &misnesting_clip());
    assert_eq!(pieces_containing(&result, (10000000, 22500000)), 0);
}

#[test]
fn a_point_strictly_inside_a_polygon() {
    let wide = [
        poly(&[
            (0, 0),
            (2000000, 0),
            (2000000, 5000000),
            (8000000, 5000000),
            (8000000, 0),
            (10000000, 0),
            (10000000, 10000000),
            (0, 10000000),
        ]),
        poly(&[
            (0, 0),
            (100, 0),
            (100, 5),
            (51, 5),
            (51, 25),
            (100, 25),
            (100, 30),
            (0, 30),
            (0, 25),
            (50, 25),
            (50, 5),
            (0, 5),
        ]),
        poly(&[
            (0, 0),
            (1000000, 0),
            (1000000, 1000000),
            (500001, 1000000),
            (500001, 5000000),
            (500000, 5000000),
            (500000, 1000000),
            (0, 1000000),
        ]),
    ];
    for mut polygon in wide {
        for _ in 0..2 {
            let point = interior_point(&polygon).unwrap();
            assert!(polygon.contains(point, false));
            polygon.points.reverse();
        }
    }
    assert_eq!(interior_point(&poly(&[(0, 0), (1000, 0), (1000, 1), (0, 1)])), None);
    let mut rows = vec![(0, 0), (100, 0)];
    for y in (1..100).step_by(2) {
        rows.extend([(100, y), (1, y), (1, y + 1), (100, y + 1)]);
    }
    rows.push((0, 100));
    assert_eq!(interior_point(&poly(&rows)), None);
}

#[test]
fn a_correctly_nested_result_converts_in_the_order_of_its_tree() {
    let subject = vec![
        poly(&[(0, 0), (10000000, 0), (10000000, 10000000), (0, 10000000)]),
        poly(&[(2000000, 2000000), (2000000, 8000000), (8000000, 8000000), (8000000, 2000000)]),
        poly(&[(4000000, 4000000), (6000000, 4000000), (6000000, 6000000), (4000000, 6000000)]),
        poly(&[(20000000, 0), (32000000, 0), (32000000, 12000000), (20000000, 12000000)]),
        poly(&[(21000000, 1000000), (21000000, 4000000), (24000000, 4000000), (24000000, 1000000)]),
        poly(&[(26000000, 6000000), (26000000, 10000000), (30000000, 10000000), (30000000, 6000000)]),
    ];
    let clip = vec![poly(&[(31000000, -1000000), (33000000, -1000000), (33000000, 1000000), (31000000, 1000000)])];
    let expected = vec![
        ex(
            &[
                (31000000, 1000000),
                (32000000, 1000000),
                (32000000, 12000000),
                (20000000, 12000000),
                (20000000, 0),
                (31000000, 0),
            ],
            &[
                &[(26000000, 10000000), (30000000, 10000000), (30000000, 6000000), (26000000, 6000000)],
                &[(21000000, 4000000), (24000000, 4000000), (24000000, 1000000), (21000000, 1000000)],
            ],
        ),
        ex(
            &[(10000000, 10000000), (0, 10000000), (0, 0), (10000000, 0)],
            &[&[(2000000, 8000000), (8000000, 8000000), (8000000, 2000000), (2000000, 2000000)]],
        ),
        ex(&[(6000000, 6000000), (4000000, 6000000), (4000000, 4000000), (6000000, 4000000)], &[]),
    ];
    assert_eq!(diff_ex(&subject, &clip), expected);
}

#[test]
fn loops_of_a_correctly_nested_union_chain_in_the_order_of_its_tree() {
    let loops = vec![
        poly(&[(0, 0), (10000000, 0), (10000000, 10000000), (0, 10000000)]),
        poly(&[(1000000, 1000000), (9000000, 1000000), (9000000, 9000000), (1000000, 9000000)]),
        poly(&[(2000000, 2000000), (8000000, 2000000), (8000000, 8000000), (2000000, 8000000)]),
        poly(&[(20000000, 0), (32000000, 0), (32000000, 12000000), (20000000, 12000000)]),
        poly(&[(21000000, 1000000), (31000000, 1000000), (31000000, 11000000), (21000000, 11000000)]),
    ];
    let expected = vec![
        poly(&[(10000000, 10000000), (0, 10000000), (0, 0), (10000000, 0)]),
        poly(&[(9000000, 1000000), (9000000, 9000000), (1000000, 9000000), (1000000, 1000000)]),
        poly(&[(8000000, 8000000), (2000000, 8000000), (2000000, 2000000), (8000000, 2000000)]),
        poly(&[(32000000, 12000000), (20000000, 12000000), (20000000, 0), (32000000, 0)]),
        poly(&[(31000000, 1000000), (31000000, 11000000), (21000000, 11000000), (21000000, 1000000)]),
    ];
    assert_eq!(union_pt_chained_outside_in(&loops), expected);
}

#[test]
fn a_clockwise_sliver_comes_back_as_returned() {
    let subject = vec![poly(&[(875000, 200000), (900002, 175002), (950001, 150004)])];
    let clip = vec![poly(&[(879409, 185299), (950000, 150004), (1000000, 200000)])];
    let result = diff_ex(&subject, &clip);
    assert_eq!(result.len(), 2);
    assert_eq!(result.iter().filter(|e| !e.contour.is_counter_clockwise() && e.holes.is_empty()).count(), 1);
    assert!(result.iter().all(|e| e.holes.is_empty()));
    assert!(close_to(area_ex(&result), area_of(&diff(&subject, &clip)), 1e-9));
}

#[test]
fn an_even_odd_union_of_a_retracing_path() {
    let subject = vec![poly(&[
        (3, 0),
        (3, 5),
        (0, 3),
        (5, 3),
        (0, 5),
        (5, 3),
        (0, 3),
        (0, 0),
        (0, 3),
        (5, 3),
        (0, 0),
        (3, 3),
        (2, 3),
    ])];
    let nested = area_ex(&union_ex_filled(&subject, FillRule::EvenOdd));
    let flat = area_of(&union_filled(&subject, FillRule::EvenOdd));
    assert!(close_to(nested, flat, 1e-9), "{nested} {flat}");
}
