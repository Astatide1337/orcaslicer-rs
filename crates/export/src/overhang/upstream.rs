//! Sampling cases from tests/fff_print/test_extrusion_processor.cpp.
use super::*;
use orca_toolpath::ExtrusionRole;

const SCALE: Scale = Scale::Standard;
const WIDTH: f32 = 0.42;
const INSET: f64 = 0.21;

fn polygon(outline: &[[f64; 2]]) -> ExPolygon {
    let mut contour = Polygon::new(outline.iter().map(|&[x, y]| Point::new_scale(SCALE, x, y)).collect());
    contour.set_counter_clockwise(true);
    ExPolygon { contour, holes: vec![] }
}

fn sample(
    outline: &[[f64; 2]],
    wall: [[f64; 2]; 2],
    speed: &dyn Fn(f32) -> f32,
    fan: f32,
    probe: bool,
) -> Vec<Extended> {
    let below = Boundaries::new(&[polygon(outline)], SCALE);
    let sampler = Sampler {
        below: &below,
        offset: WIDTH / 2.,
        min_spacing: f64::from(WIDTH) * 0.25,
        fan_overlap: fan,
        width_inv: 1. / WIDTH,
        speed,
    };
    let wall = wall.map(|[x, y]| {
        let p = Point::new_scale(SCALE, x, y);
        [SCALE.unscaled(p.x), SCALE.unscaled(p.y), 0.]
    });
    let points = sampler.with_crossings(&wall);
    let points = if probe { sampler.probe(points) } else { points };
    sampler.split_near_edges(&points)
}

fn affected_length(points: &[Extended], affected: impl Fn(f32) -> bool) -> f64 {
    points
        .windows(2)
        .filter(|w| affected(w[0].distance) || affected(w[1].distance))
        .map(|w| norm(sub(w[1].position, w[0].position)))
        .sum()
}

fn dished(speed: &dyn Fn(f32) -> f32) -> f32 {
    sample(&[[0., 0.], [20., -0.03], [40., 0.], [40., -10.], [0., -10.]], [[0., 0.2], [40., 0.2]], speed, -1., true)
        .iter()
        .map(|p| p.distance)
        .reduce(f32::max)
        .unwrap()
}

#[test]
fn overhang_reading_is_kept_when_speed_changes() {
    let expected = (0.2 + INSET) as f32 + 0.03;
    assert!((dished(&|d| (200. - 400. * d).round()) - expected).abs() <= 0.015);
}

#[test]
fn overhang_reading_is_dropped_at_constant_speed() {
    let expected = (0.2 + INSET) as f32;
    assert!((dished(&|_| 50.) - expected).abs() <= 0.015);
}

fn narrow_pocket(center: f64) -> f64 {
    let (left, right) = (center - 1., center + 1.);
    let points = sample(
        &[[0., 0.], [left, 0.], [left, -0.3], [right, -0.3], [right, 0.], [40., 0.], [40., -10.], [0., -10.]],
        [[0., -INSET], [40., -INSET]],
        &|d| if d <= 0.2 { 100. } else { 50. },
        -1.,
        true,
    );
    affected_length(&points, |d| d > 0.2)
}

#[test]
fn coarse_probing_finds_unsupported_pocket_away_from_midpoint() {
    let slowed = narrow_pocket(10.);
    assert!(slowed > 0. && slowed < 5., "{slowed}");
}

#[test]
fn coarse_probing_brackets_narrow_slowdown_at_midpoint() {
    let slowed = narrow_pocket(20.);
    assert!(slowed > 0. && slowed < 5., "{slowed}");
}

#[test]
fn probing_does_not_extend_corner_slowdown_along_supported_wall() {
    let outline = [[0., 0.], [32., 0.], [32., -30.], [0., -30.]];
    let end_gap = INSET - 0.2;
    let wall = [[INSET, -end_gap], [INSET, end_gap - 30.]];
    let speed = |d: f32| (200. - 400. * d).round();
    let slowed = |probe| affected_length(&sample(&outline, wall, &speed, -1., probe), |d| speed(d) < speed(0.));
    let unsampled = slowed(false);
    assert!(unsampled > 0.);
    assert!(slowed(true) <= unsampled);
}

fn edge(end_x: f64, speed: &dyn Fn(f32) -> f32, fan: f32) -> Vec<Extended> {
    sample(&[[0., 0.], [74., 0.], [74., -10.], [0., -10.]], [[64., -INSET], [end_x, -INSET]], speed, fan, true)
}

fn edge_speed(d: f32) -> f32 {
    if d < WIDTH / 2. { 70. } else { 15. }
}

#[test]
fn crossing_a_step_limits_slowdown_and_cooling_to_the_edge() {
    let points = edge(-(0.384 - INSET), &edge_speed, 0.75);
    let slowed = affected_length(&points, |d| edge_speed(d) < edge_speed(0.));
    let cooled = affected_length(&points, |d| 1. - d / WIDTH <= 0.75);
    assert!(slowed > 0. && slowed < 3. * 0.42, "{slowed}");
    assert!(cooled > 0. && cooled < 3. * 0.42, "{cooled}");
}

#[test]
fn wall_splits_where_only_fan_changes() {
    let points = edge(0.05, &edge_speed, 0.75);
    let cooled = affected_length(&points, |d| 1. - d / WIDTH <= 0.75);
    assert!(affected_length(&points, |d| edge_speed(d) < edge_speed(0.)).abs() <= 1e-9);
    assert!(cooled > 0. && cooled < 3. * 0.42, "{cooled}");
}

#[test]
fn wall_keeps_only_its_ends_and_crossing_when_speed_and_fan_are_constant() {
    assert_eq!(edge(-(0.384 - INSET), &|_| 70., 0.05).len(), 3);
}

#[test]
fn curl_slowdown_uses_the_layer_directly_below() {
    let outline = |y| vec![polygon(&[[0., y], [40., y], [40., 10.], [0., 10.]])];
    let point = |x| Point::new_scale(SCALE, x, 0.2);
    let stale = Layer { lslices: outline(1.), ..Default::default() };
    let below = Layer {
        lslices: outline(0.),
        curled_lines: vec![CurledLine { line: Line::new(point(1.), point(39.)), height: 1. }],
        ..Default::default()
    };
    let wall = ExtrusionPath::new(
        Polyline3::new(vec![Point3::new_scale(SCALE, 1., 0.2, 0.), Point3::new_scale(SCALE, 39., 0.2, 0.)]),
        ExtrusionRole::ExternalPerimeter,
        0.08,
        0.4,
        0.2,
    );
    let limits = SpeedLimits {
        overlaps: &[100., 0.],
        speeds: &[FloatOrPercent { value: 100., percent: false }, FloatOrPercent { value: 20., percent: false }],
        external_perimeter_speed: 100.,
        original_speed: 100.,
        slow_down_for_curled_edges: true,
        fan_overlap: -1.,
    };
    for prepared_before in 0..3 {
        let mut estimator = Estimator::default();
        if prepared_before >= 1 {
            estimator.prepare(0, Some((0, &stale)), SCALE);
        }
        if prepared_before >= 2 {
            estimator.prepare(0, Some((1, &below)), SCALE);
        }
        estimator.prepare(0, Some((1, &below)), SCALE);
        let points = estimator.estimate(0, &wall, &limits, SCALE);
        assert!(!points.is_empty());
        for p in points {
            assert!((p.speed - 60.).abs() <= 0.5, "{p:?}");
            assert!((p.overlap - 0.5).abs() <= 1e-3, "{p:?}");
        }
    }
}

#[test]
fn wall_speed_uses_the_layer_directly_below_after_skipped_preparations() {
    let layer = |edge| Layer {
        lslices: vec![polygon(&[[0., edge], [40., edge], [40., -10.], [0., -10.]])],
        ..Default::default()
    };
    let stale = layer(0.2);
    let below = layer(0.);
    let current = layer(0.4);
    let wall = ExtrusionPath::new(
        Polyline3::new(vec![Point3::new_scale(SCALE, 1., 0.01, 0.), Point3::new_scale(SCALE, 39., 0.01, 0.)]),
        ExtrusionRole::ExternalPerimeter,
        0.08,
        WIDTH,
        0.2,
    );
    let limits = SpeedLimits {
        overlaps: &[100., 0.],
        speeds: &[FloatOrPercent { value: 100., percent: false }, FloatOrPercent { value: 20., percent: false }],
        external_perimeter_speed: 100.,
        original_speed: 100.,
        slow_down_for_curled_edges: false,
        fan_overlap: -1.,
    };
    let mut continuous = Estimator::default();
    let estimate = |estimator: &Estimator| {
        estimator.estimate(0, &wall, &limits, SCALE).into_iter().map(|p| (p.p, p.speed, p.overlap)).collect::<Vec<_>>()
    };
    continuous.prepare(0, Some((0, &stale)), SCALE);
    let stale_result = estimate(&continuous);
    continuous.prepare(0, Some((1, &below)), SCALE);
    let expected = estimate(&continuous);
    assert!(expected.iter().any(|(_, speed, _)| *speed < 100.));
    assert_ne!(stale_result, expected);
    for prior in [None, Some((0, &stale)), Some((2, &current))] {
        let mut estimator = Estimator::default();
        estimator.prepare(0, prior, SCALE);
        estimator.prepare(0, Some((1, &below)), SCALE);
        assert_eq!(estimate(&estimator), expected);
    }
}
