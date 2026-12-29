use orca_arrange::{ArrangeParams, ArrangePolygon, Bed, arrange, imex::*};
use orca_config::imex::ZoneBox;
use orca_geometry::{BoundingBox, ExPolygon, FillRule, Scale, intersection_filled};
use std::slice::from_ref;

const LEFT: ZoneBox = ZoneBox::new([0., 0.], [150., 200.]);
const RIGHT: ZoneBox = ZoneBox::new([150., 0.], [300., 200.]);
const STRIP: ZoneBox = ZoneBox::new([120., 0.], [150., 200.]);
const SCALE: Scale = Scale::Standard;

fn copy() -> ImexArrangeZones {
    ImexArrangeZones { primary_zone: LEFT, collision_zones: vec![] }
}
fn mirror() -> ImexArrangeZones {
    ImexArrangeZones { primary_zone: LEFT, collision_zones: vec![STRIP] }
}
fn bounds(min: [f64; 2], max: [f64; 2]) -> BoundingBox {
    let point = |[x, y]: [f64; 2]| orca_geometry::Point::new_scale(SCALE, x, y);
    BoundingBox::new(point(min), point(max))
}
fn shrunk_bed() -> Bed {
    Bed::Box(bounds([1., 1.], [299., 199.]))
}
fn part(w: f64, d: f64) -> ArrangePolygon {
    ArrangePolygon {
        poly: ExPolygon { contour: bounds([-w / 2., -d / 2.], [w / 2., d / 2.]).polygon(), holes: vec![] },
        inflation: SCALE.scaled(1.),
        extrude_ids: vec![0],
        height: 10.,
        bed_idx: 0,
        ..Default::default()
    }
}
fn squares(count: usize, size: f64) -> Vec<ArrangePolygon> {
    (0..count).map(|itemid| ArrangePolygon { itemid, ..part(size, size) }).collect()
}
fn run(items: &mut [ArrangePolygon], input: &ImexArrangeInput) {
    let params = ArrangeParams::default();
    let imex = ImexArranger::new(input, &params, &shrunk_bed());
    let mut fixed = vec![];
    imex.add_keep_outs(&mut fixed);
    let before = items.to_vec();
    arrange(items, &fixed, &imex.bed_shape(), &params, &mut ());
    imex.finish(items, &before, &fixed, &params);
}
fn extents(items: &[ArrangePolygon]) -> ZoneBox {
    let points: Vec<_> = items
        .iter()
        .flat_map(|ap| ap.transformed_poly().contour.points)
        .map(|p| [SCALE.unscaled(p.x), SCALE.unscaled(p.y)])
        .collect();
    ZoneBox::from_points(&points).unwrap()
}
fn inside(b: ZoneBox, outer: ZoneBox) -> bool {
    (0..2).all(|i| b.min[i] >= outer.min[i] && b.max[i] <= outer.max[i])
}
fn crosses(ap: &ArrangePolygon, b: ZoneBox) -> bool {
    !intersection_filled(
        from_ref(&ap.transformed_poly().contour),
        from_ref(&bounds(b.min, b.max).polygon()),
        FillRule::NonZero,
    )
    .is_empty()
}
fn near(value: f64, expected: f64, tolerance: f64) {
    assert!((value - expected).abs() <= tolerance, "{value} vs {expected} within {tolerance}");
}

// tests/libslic3r/test_imex_arrange.cpp:98
#[test]
fn no_zones() {
    let input = ImexArrangeInput { beds: vec![None, None], adds_plates: true, ..Default::default() };
    let imex = ImexArranger::new(&input, &ArrangeParams::default(), &shrunk_bed());
    assert!(!imex.active());
    assert_eq!(imex.bed_shape().bounds(), shrunk_bed().bounds());
    let mut fixed = vec![];
    imex.add_keep_outs(&mut fixed);
    assert!(fixed.is_empty());
}

// tests/libslic3r/test_imex_arrange.cpp:112
#[test]
fn shared_zone_avoids_strip() {
    let mut shifted = mirror();
    shifted.primary_zone.max[0] += 1e-9;
    let input = ImexArrangeInput {
        beds: vec![Some(mirror()), Some(shifted)],
        adds_plates: true,
        added_plate: Some(mirror()),
        ..Default::default()
    };
    let imex = ImexArranger::new(&input, &ArrangeParams::default(), &shrunk_bed());
    assert_eq!(imex.bed_shape().bounds(), bounds([1., 1.], [149., 199.]));
    let mut items = squares(20, 20.);
    run(&mut items, &input);
    for ap in &items {
        assert!(ap.bed_idx >= 0);
        assert!(!crosses(ap, STRIP));
    }
}

// tests/libslic3r/test_imex_arrange.cpp:137
#[test]
fn centers_parallel_plate_next_to_primary() {
    let input = ImexArrangeInput { beds: vec![Some(mirror()), None], adds_plates: true, ..Default::default() };
    let imex = ImexArranger::new(&input, &ArrangeParams::default(), &shrunk_bed());
    assert_eq!(imex.bed_shape().bounds(), shrunk_bed().bounds());
    let mut items = squares(4, 20.);
    run(&mut items, &input);
    assert!(items.iter().all(|p| p.bed_idx == 0));
    let pile = extents(&items);
    assert!(inside(pile, LEFT));
    near(pile.center()[0], 75., 5.);
    near(pile.center()[1], 100., 5.);
}

// tests/libslic3r/test_imex_arrange.cpp:159
#[test]
fn primary_next_to_parallel_uses_full_bed() {
    let input = ImexArrangeInput { beds: vec![None, Some(mirror())], adds_plates: true, ..Default::default() };
    let mut items = squares(4, 20.);
    run(&mut items, &input);
    assert!(items.iter().all(|p| p.bed_idx == 0));
    near(extents(&items).center()[0], 150., 5.);
}

// tests/libslic3r/test_imex_arrange.cpp:172
#[test]
fn oversize_parts_remain_unarranged() {
    for adds_plates in [false, true] {
        let beds = if adds_plates { vec![Some(copy()), None] } else { vec![Some(copy())] };
        let input = ImexArrangeInput { beds, adds_plates, ..Default::default() };
        let mut items = [part(180., 50.)];
        run(&mut items, &input);
        assert_eq!(items[0].bed_idx, -1);
    }
}

// tests/libslic3r/test_imex_arrange.cpp:191
#[test]
fn strip_allows_brim_and_margin() {
    let input = ImexArrangeInput { beds: vec![Some(mirror())], brim: 5., ..Default::default() };
    let imex = ImexArranger::new(&input, &ArrangeParams::default(), &shrunk_bed());
    let mut fixed = vec![];
    imex.add_keep_outs(&mut fixed);
    assert_eq!(fixed.len(), 1);
    assert_eq!(BoundingBox::from_points(&fixed[0].poly.contour.points, false), bounds([114., -6.], [156., 206.]));
}

// tests/libslic3r/test_imex_arrange.cpp:207
#[test]
fn added_plates_use_their_own_zones() {
    let mut input = ImexArrangeInput {
        beds: vec![Some(copy())],
        adds_plates: true,
        added_plate: Some(mirror()),
        ..Default::default()
    };
    let bed = shrunk_bed();
    let params = ArrangeParams::default();
    let imex = ImexArranger::new(&input, &params, &bed);
    assert_ne!(imex.bed_shape().bounds(), bed.bounds());
    let mut fixed = vec![];
    imex.add_keep_outs(&mut fixed);
    assert_eq!(fixed.iter().filter(|p| p.bed_idx == 0).count(), 0);
    assert_eq!(fixed.iter().filter(|p| p.bed_idx == 1).count(), 1);

    input.added_plate = None;
    let imex = ImexArranger::new(&input, &params, &bed);
    assert_eq!(imex.bed_shape().bounds(), bed.bounds());
    fixed.clear();
    imex.add_keep_outs(&mut fixed);
    assert!(fixed.iter().all(|p| p.bed_idx == 0));

    input.added_plate = Some(ImexArrangeZones { primary_zone: RIGHT, collision_zones: vec![] });
    let imex = ImexArranger::new(&input, &params, &bed);
    assert_eq!(imex.bed_shape().bounds(), bed.bounds());

    input.adds_plates = false;
    let imex = ImexArranger::new(&input, &params, &bed);
    assert_ne!(imex.bed_shape().bounds(), bed.bounds());
}

// tests/libslic3r/test_imex_arrange.cpp:250
#[test]
fn zone_narrower_than_margins() {
    let zone = ImexArrangeZones { primary_zone: ZoneBox::new([0., 0.], [1.5, 200.]), collision_zones: vec![] };
    let input = ImexArrangeInput { beds: vec![Some(zone)], ..Default::default() };
    let imex = ImexArranger::new(&input, &ArrangeParams::default(), &shrunk_bed());
    assert_eq!(imex.bed_shape().bounds(), shrunk_bed().bounds());
    let mut items = squares(1, 20.);
    run(&mut items, &input);
    assert_eq!(items[0].bed_idx, -1);
}

// tests/libslic3r/test_imex_arrange.cpp:263
#[test]
fn spill_onto_primary_plate() {
    let input = ImexArrangeInput { beds: vec![Some(copy())], adds_plates: true, ..Default::default() };
    let mut items = squares(16, 40.);
    run(&mut items, &input);
    let mut spilled = vec![];
    for ap in items {
        assert!(ap.bed_idx >= 0);
        if ap.bed_idx == 0 {
            assert!(inside(extents(from_ref(&ap)), LEFT));
        } else {
            spilled.push(ap);
        }
    }
    assert!(!spilled.is_empty());
    near(extents(&spilled).center()[0], 150., 10.);
}

#[test]
fn reads_added_plate_and_brim_from_config() {
    use orca_config::{DynamicConfig, Value, enums::BrimType};

    let mut cfg = DynamicConfig::default();
    for (key, value) in [
        ("is_imex", Value::Bool(true)),
        ("imex_gantry_count", Value::Int(1)),
        ("imex_tools_per_gantry", Value::Int(2)),
        ("imex_mode_names", Value::Strings(vec!["mirror".into()])),
        ("imex_mode_active_tools", Value::Strings(vec!["0:P,1:M".into()])),
        ("imex_parallel_mode", Value::String("mirror".into())),
        ("printable_area", Value::Points(vec![[0., 0.], [300., 0.], [300., 200.], [0., 200.]])),
        ("brim_type", Value::Enum(BrimType::AutoBrim as i32)),
        ("brim_width", Value::Float(4.)),
        ("brim_object_gap", Value::Float(1.)),
    ] {
        cfg.insert(key, value);
    }
    let mut input = ImexArrangeInput { adds_plates: true, ..Default::default() };
    input.read_config(&cfg);
    assert_eq!(input.added_plate, Some(mirror()));
    assert_eq!(input.brim, 5.);

    cfg.insert("brim_type", Value::Enum(BrimType::InnerOnly as i32));
    input.adds_plates = false;
    input.read_config(&cfg);
    assert_eq!(input.added_plate, None);
    assert_eq!(input.brim, 0.);
}
