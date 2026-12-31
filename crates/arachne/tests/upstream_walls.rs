//! Scenarios from the pinned tests/libslic3r/test_arachne_walls.cpp.

use orca_arachne::{Strategy, WallParams, WallToolPaths, graph::Graph};
use orca_geometry::{BoundingBox, ExPolygon, Join, Point, Polygon, Scale, offset_ex};

const S: Scale = Scale::Standard;
const NOZZLE: f64 = 0.4;

fn polygon(points: &[(i64, i64)]) -> Polygon {
    Polygon::new(points.iter().map(|&(x, y)| Point::new(x, y)).collect())
}
fn millimetres(points: &[(f64, f64)]) -> Polygon {
    Polygon::new(points.iter().map(|&(x, y)| Point::new(S.scaled(x), S.scaled(y))).collect())
}
fn mm(factor: f64) -> f32 {
    (factor * NOZZLE) as f32
}
fn spacing(width: f32, height: f32) -> i64 {
    S.scaled(f64::from(width - height * (1. - 0.25 * std::f64::consts::PI) as f32))
}

/// Segments of one inset that repeat within 0.1 mm, after "0.28mm Extra Draft @BBL X1C" walls of a
/// 0.5 mm frame with a precise outer wall.
fn duplicate_segments(min_bead_percent: u32) -> usize {
    let loss = 1. - 0.25 * std::f64::consts::PI;
    let outer_width = S.scaled(0.42);
    let outer = S.scaled(0.42 - 0.28 * loss);
    let inner = S.scaled(0.45 - 0.28 * loss);
    let frame = ExPolygon {
        contour: millimetres(&[(0., 0.), (20., 0.), (20., 20.), (0., 20.)]),
        holes: vec![millimetres(&[(0.5, 0.5), (0.5, 19.5), (19.5, 19.5), (19.5, 0.5)])],
    };
    let outline: Vec<Polygon> = offset_ex(&frame, -((outer_width - outer) as f32), Join::MITER)
        .into_iter()
        .flat_map(|e| std::iter::once(e.contour).chain(e.holes))
        .collect();
    let mut params = WallParams::new(S);
    params.min_bead_width = mm(f64::from(min_bead_percent) / 100.);
    params.min_feature_size = mm(0.25);
    params.wall_transition_filter_deviation = mm(0.25);
    params.wall_transition_length = mm(1.0);
    let offset = -(outer_width / 2 - outer / 2);
    let walls = WallToolPaths::generate(&outline, [outer, inner], 2, offset, 0.28, &params, S).unwrap();
    let segments: Vec<(Point, Point, usize)> = walls
        .toolpaths
        .iter()
        .flatten()
        .flat_map(|line| line.junctions.windows(2).map(|j| (j[0].p, j[1].p, line.inset)))
        .collect();
    assert!(!segments.is_empty());
    let tolerance = S.scaled(0.1);
    let near = |a: Point, b: Point| (a.x - b.x).abs() <= tolerance && (a.y - b.y).abs() <= tolerance;
    let mut duplicates = 0;
    for (i, a) in segments.iter().enumerate() {
        for b in &segments[i + 1..] {
            let same = near(a.0, b.0) && near(a.1, b.1) || near(a.0, b.1) && near(a.1, b.0);
            duplicates += usize::from(a.2 == b.2 && same);
        }
    }
    duplicates
}

#[test]
fn walls_of_a_thin_frame_do_not_coincide() {
    assert_eq!(duplicate_segments(50), 0);
    assert_eq!(duplicate_segments(60), 0);
}

/// Orca #14376: inside the one-to-two transition band two beads must stay two.
#[test]
fn widening_keeps_two_beads_in_the_transition_band() {
    let (outer, inner, min_bead) = (0.42, 0.45, 0.34);
    let strategy = Strategy {
        scale: S,
        outer: S.scaled(outer),
        inner: S.scaled(inner),
        transition_length: S.scaled(0.40),
        angle: std::f32::consts::FRAC_PI_4,
        thin_walls: true,
        min_bead: S.scaled(min_bead),
        min_feature: S.scaled(0.10),
        split: (2. * min_bead / outer - 1.).clamp(0.01, 0.99),
        add: (min_bead / inner).clamp(0.01, 0.99),
        limit: 4,
        offset: 0,
        radius: 1,
        min_ratio: 0.5,
    };
    let thickness = S.scaled(0.50);
    assert!(thickness > S.scaled(inner) && thickness < strategy.transition_thickness(1));
    let beading = strategy.compute(thickness, 2);
    assert_eq!(beading.widths.len(), 2);
    assert!(beading.widths.iter().all(|&w| w <= S.scaled(inner)), "{:?}", beading.widths);
}

/// A long strip with shallow notches: simplifying it meets nearly parallel lines whose intersection
/// lies metres away, which must never replace a vertex.
#[test]
fn toolpaths_stay_inside_a_nearly_straight_notched_strip() {
    #[rustfmt::skip]
    let strip = polygon(&[
        (7087503, -23391709), (7087132, -20561941), (7086747, -20553248), (7073628, -20405423),
        (7073626, -20392159), (7086708, -20244320), (7087091, -20235627), (7086662, -16961945),
        (7086277, -16953252), (7073158, -16805426), (7073156, -16792162), (7086238, -16644323),
        (7086621, -16635629), (7086192, -13361943), (7085807, -13353250), (7072688, -13205426),
        (7072686, -13192162), (7085768, -13044324), (7086151, -13035631), (7085722, -9761944),
        (7085337, -9753253), (7072218, -9605425), (7072216, -9592161), (7085298, -9444322),
        (7085681, -9435629), (7085253, -6161945), (7084868, -6153252), (7071749, -6005424),
        (7071747, -5992161), (7084828, -5844323), (7085211, -5835630), (7084783, -2561944),
        (7084398, -2553251), (7071279, -2405423), (7071277, -2392160), (7084358, -2244322),
        (7084741, -2235629), (7084313, 1038057), (7083928, 1046751), (7070809, 1194575),
        (7070807, 1207839), (7083888, 1355677), (7084271, 1364370), (7083843, 4638057),
        (7083458, 4646751), (7070339, 4794575), (7070337, 4807839), (7083418, 4955677),
        (7083801, 4964370), (7083372, 8238057), (7082987, 8246750), (7069868, 8394573),
        (7069866, 8407837), (7082948, 8555676), (7083331, 8564369), (7082902, 11838056),
        (7082517, 11846749), (7069398, 11994573), (7069396, 12007837), (7082478, 12155676),
        (7082861, 12164370), (7082432, 15438057), (7082047, 15446750), (7068928, 15594573),
        (7068926, 15607837), (7082008, 15755676), (7082391, 15764369), (7081962, 19038059),
        (7081577, 19046752), (7068458, 19194574), (7068456, 19207839), (7081538, 19355678),
        (7081921, 19364372), (7081495, 22594134), (6593891, 22594071), (6594318, 19358230),
        (6581172, 19201141), (6594355, 19044073), (6594788, 15758227), (6581642, 15601139),
        (6594825, 15444071), (6595258, 12158228), (6582111, 12001139), (6595295, 11844070),
        (6595728, 8558227), (6582582, 8401139), (6595765, 8244072), (6596197, 4958229),
        (6583052, 4801135), (6596236, 4644072), (6596667, 1358228), (6583522, 1201135),
        (6596706, 1044072), (6597137, -2241771), (6583992, -2398865), (6597176, -2555929),
        (6597607, -5841771), (6584462, -5998865), (6597646, -6155929), (6598078, -9441771),
        (6584931, -9598860), (6598115, -9755930), (6598548, -13041773), (6585402, -13198861),
        (6598585, -13355929), (6599018, -16641771), (6585871, -16798860), (6599055, -16955931),
        (6599488, -20241769), (6586342, -20398858), (6599525, -20555927), (6599898, -23391773),
    ]);
    let mut params = WallParams::new(S);
    params.min_bead_width = mm(0.85);
    params.min_feature_size = mm(0.25);
    params.wall_transition_length = 0.4;
    params.wall_transition_filter_deviation = mm(0.25);
    let width = spacing(0.4, 0.2);
    let mut bounds = BoundingBox::from_points(&strip.points, false);
    let size = bounds.size();
    let count = (size.x.max(size.y) / width + 1) as usize;
    let walls = WallToolPaths::generate(&[strip], [width, width], count, 0, 0.2, &params, S).unwrap();
    bounds.offset(S.scale(0.1));
    let junctions: Vec<Point> = walls.toolpaths.iter().flatten().flat_map(|l| &l.junctions).map(|j| j.p).collect();
    assert!(!junctions.is_empty());
    for p in junctions {
        assert!(bounds.contains(p), "{p:?}");
    }
}

/// A sliver whose apex lies metres away has a Voronoi diagram that rotating cannot repair.
#[test]
fn no_toolpaths_from_an_unrepairable_voronoi_diagram() {
    let slivers = [
        polygon(&[(7085722, -9761944), (7086662, -16961944), (8169022, -8295690726)]),
        polygon(&[(8805310, -23391484), (8008853, 6064690973), (8534015, -23391518)]),
    ];
    for sliver in slivers {
        let width = spacing(0.4, 0.2);
        let graph = Graph::construct(&[sliver], S.scaled(0.8), 10f64.to_radians());
        let mut graph = graph.unwrap_or_default();
        let strategy = Strategy {
            scale: S,
            outer: width,
            inner: width,
            transition_length: S.scaled(0.4),
            angle: 10f32.to_radians(),
            thin_walls: false,
            min_bead: S.scaled(0.85 * 0.4),
            min_feature: S.scaled(0.25 * 0.4),
            split: 0.5,
            add: 0.5,
            limit: 260,
            offset: 0,
            radius: 1,
            min_ratio: 0.5,
        };
        graph.transition(&strategy, false, S.scaled(100.), S.scaled(0.25 * 0.4));
        let lines = graph.segments(&strategy, S.scaled(0.4));
        assert_eq!(lines.iter().flatten().map(|l| l.junctions.len()).sum::<usize>(), 0);
    }
}

/// The inner contours of neighbouring holes meet on the centerline of a filled web; the contour must
/// still close outside the holes.
#[test]
fn inner_contour_stays_out_of_holes_separated_by_filled_webs() {
    let holes = [
        millimetres(&[(10.2, 10.65), (10.15, 17.65), (17.75, 17.75), (17.7, 10.65)]),
        millimetres(&[(1.85, 10.15), (1.8, 17.7), (9.4, 17.7), (9.45, 10.15)]),
        millimetres(&[(10.15, 1.85), (10.1, 8.85), (17.75, 8.85), (17.7, 1.8)]),
    ];
    let mut outline = vec![millimetres(&[(19.55, 0.), (19.55, 19.5), (0., 19.55), (0., 0.)])];
    outline.extend(holes.iter().cloned());
    let mut params = WallParams::new(S);
    params.min_bead_width = mm(0.85);
    params.min_feature_size = mm(0.25);
    params.wall_transition_length = mm(1.0);
    params.wall_transition_filter_deviation = mm(0.25);
    let widths = [spacing(0.42, 0.2), spacing(0.45, 0.2)];
    let walls = WallToolPaths::generate(&outline, widths, 2, 0, 0.2, &params, S).unwrap();
    // A point lies in the area of the contours when an odd number of them surround it.
    let filled = |p: Point| walls.inner_contour.iter().filter(|c| c.contains(p, false)).count() % 2 == 1;
    assert!(filled(Point::new(S.scaled(5.), S.scaled(5.))));
    for hole in &holes {
        assert!(!filled(hole.centroid().unwrap()), "{hole:?}");
    }
}
