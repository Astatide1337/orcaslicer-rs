use SketchConstraintType::*;
use orca_cad::*;
#[test]
fn rough_quad_to_rectangle() {
    let mut points = [[0., 0.], [8., 1.], [9., 5.], [-1., 4.]];
    let cs = [
        (Fix, 0, -1, 0.),
        (LockX, 0, -1, 0.),
        (LockY, 0, -1, 0.),
        (Horizontal, 0, 1, 0.),
        (Vertical, 1, 2, 0.),
        (Horizontal, 2, 3, 0.),
        (Vertical, 3, 0, 0.),
        (Distance, 0, 1, 10.),
        (Distance, 1, 2, 6.),
    ]
    .map(|(kind, a, b, value)| SketchConstraintDef { kind, a, b, value, ..Default::default() });
    solve(&mut points, &cs).unwrap();
    for (p, q) in points.into_iter().zip([[0., 0.], [10., 0.], [10., 6.], [0., 6.]]) {
        assert!((p[0] - q[0]).hypot(p[1] - q[1]) < 1e-3)
    }
}
#[test]
fn concentric_and_diameter() {
    let mut f = Feature {
        entities: vec![
            SketchEntity { kind: EntityType::Circle, center: [3., 4.], radius: 5., ..Default::default() },
            SketchEntity { kind: EntityType::Arc, p0: [1., 0.], p1: [0., 1.], radius: 1., ..Default::default() },
        ],
        entity_constraints: vec![
            SketchEntityConstraintDef { kind: Concentric, ea: 0, eb: 1, ..Default::default() },
            SketchEntityConstraintDef { kind: Diameter, ea: 1, value: 12., ..Default::default() },
        ],
        ..Default::default()
    };
    f.solve_sketch().unwrap();
    let arc = &f.entities[1];
    assert_eq!(arc.radius, 6.);
    for i in 0..2 {
        assert!((arc.center[i] - f.entities[0].center[i]).abs() < 1e-6)
    }
}
#[test]
fn construction_round_trip_and_history() {
    let mut d = Document::default();
    d.checkpoint();
    d.recipe.features.push(Feature {
        entities: vec![SketchEntity { construction: true, ..Default::default() }],
        ..Default::default()
    });
    d.recipe.variables.insert("length".into(), "2*6".into());
    let bytes = d.encode();
    assert_eq!(Document::decode(&bytes).unwrap().recipe, d.recipe);
    assert!(d.undo());
    assert_eq!(d.recipe, Recipe::default());
    assert!(d.redo());
    assert_eq!(d.encode(), bytes);
    assert!(d.undo());
    d.checkpoint();
    assert!(!d.redo());
    for n in [0, 1, 4, 8, 15, bytes.len() - 1] {
        assert!(Document::decode(&bytes[..n]).is_err())
    }
}
#[test]
fn contradictory_locks_are_atomic() {
    let mut p = [[1., 2.]];
    assert!(
        solve(&mut p, &[0., 2.].map(|value| SketchConstraintDef { kind: LockX, a: 0, value, ..Default::default() }))
            .is_err()
    );
    assert_eq!(p, [[1., 2.]]);
}
fn solid(sk: Feature, op: Feature) -> Document {
    let mut d = Document::default();
    d.recipe.features = vec![sk, Feature { sketch_ref: 0, ..op }];
    d
}
fn check_mesh(body: &Body) {
    let mut edges = std::collections::BTreeMap::new();
    for &[a, b, c] in &body.triangles {
        for pair in [(a, b), (b, c), (c, a)] {
            *edges.entry(pair).or_insert(0) += 1;
        }
    }
    for (&(a, b), &count) in &edges {
        assert_eq!(count, 1);
        assert_eq!(edges.get(&(b, a)), Some(&1));
    }
    assert!((body.signed_mesh_volume() / body.volume - 1.).abs() < 0.001);
}
#[test]
fn profile_rectangle_and_construction_lines() {
    let ring = vec![[-10., -10.], [10., -10.], [10., 10.], [-10., 10.]];
    let mut lines = vec![SketchEntity { construction: true, ..Default::default() }];
    for i in 0..4 {
        lines.push(SketchEntity { p0: ring[i], p1: ring[(i + 1) % 4], ..Default::default() })
    }
    for sk in [
        Feature::default(),
        Feature { profile: SketchProfile { points: ring, closed: true }, ..Default::default() },
        Feature { entities: lines, ..Default::default() },
    ] {
        for (end, span) in [(ExtrudeEnd::Blind, 5.), (ExtrudeEnd::TwoSided, 8.), (ExtrudeEnd::Symmetric, 5.)] {
            let d = solid(
                sk.clone(),
                Feature {
                    kind: CadFeatureType::Extrude,
                    distance: 5.,
                    distance2: 3.,
                    extrude_end: end,
                    flip: true,
                    ..Default::default()
                },
            );
            let body = &d.recompute().unwrap()[0];
            assert_eq!(body.volume, 400. * span);
            check_mesh(body);
        }
    }
}
#[test]
fn revolve_ring_and_partial() {
    for axis in [0, 1] {
        for angle in [360., 180.] {
            for flip in [true, false] {
                let mut points = vec![[-5., 10.], [5., 10.], [5., 20.], [-5., 20.]];
                if axis == 1 {
                    for p in &mut points {
                        p.swap(0, 1)
                    }
                }
                let d = solid(
                    Feature { profile: SketchProfile { points, closed: true }, ..Default::default() },
                    Feature {
                        kind: CadFeatureType::Revolve,
                        revolve_axis: axis,
                        revolve_angle: angle,
                        flip,
                        ..Default::default()
                    },
                );
                let b = &d.recompute().unwrap()[0];
                assert!((b.volume - angle.to_radians() * 1500.).abs() < 1e-9);
                check_mesh(b);
            }
        }
    }
}
#[test]
fn refuses_open_wires_and_unsupported_operations() {
    for sk in [
        Feature { entities: vec![SketchEntity { p1: [1., 0.], ..Default::default() }], ..Default::default() },
        Feature {
            entities: vec![SketchEntity { kind: EntityType::Circle, radius: 2., ..Default::default() }; 2],
            ..Default::default()
        },
    ] {
        assert!(solid(sk, Feature { kind: CadFeatureType::Extrude, ..Default::default() }).recompute().is_err());
    }
    let mut no_body = Document::default();
    no_body.recipe.features.push(Feature { kind: CadFeatureType::Fillet, ..Default::default() });
    assert!(no_body.recompute().is_err());
    for kind in [CadFeatureType::Revolve, CadFeatureType::Boolean] {
        assert!(solid(Feature::default(), Feature { kind, ..Default::default() }).recompute().is_err());
    }
}
#[test]
fn point_on_line_maintains_side_and_center() {
    use SketchPointRole::*;
    for (y, role, value) in [(7., Center, 0.), (9., P0, 2.), (-9., P0, 2.)] {
        let e = if role == Center {
            SketchEntity { kind: EntityType::Circle, center: [5., y], radius: 3., ..Default::default() }
        } else {
            SketchEntity { kind: EntityType::Point, p0: [4., y], ..Default::default() }
        };
        let mut sk = Feature {
            entities: vec![SketchEntity { p1: [10., 0.], ..Default::default() }, e],
            entity_constraints: vec![
                SketchEntityConstraintDef { kind: Fix, ea: 0, ra: P0, ..Default::default() },
                SketchEntityConstraintDef { kind: Fix, ea: 0, ra: P1, ..Default::default() },
                SketchEntityConstraintDef { kind: PointOnLine, ea: 1, eb: 0, ra: role, value, ..Default::default() },
            ],
            ..Default::default()
        };
        for _ in 0..2 {
            sk.solve_sketch().unwrap();
            assert!((sk.entities[1].p0[1] - y.signum() * value).abs() < 1e-6)
        }
    }
}
#[test]
fn xz_extrusion_follows_positive_y_normal() {
    let mut sk = Feature::default();
    sk.plane.normal = [0., 1., 0.];
    sk.plane.y_axis = [0., 0., 1.];
    let d = solid(sk, Feature { kind: CadFeatureType::Extrude, distance: 8., ..Default::default() });
    let b = &d.recompute().unwrap()[0];
    check_mesh(b);
    assert!(b.vertices.iter().all(|p| p[1] == 0. || p[1] == 8.));
}

#[test]
fn variables_drive_a_box_and_undo_rolls_back_errors() {
    let mut d = solid(Feature::default(), Feature { kind: CadFeatureType::Extrude, ..Default::default() });
    d.recipe.variables = Variables::from([("w".into(), "10".into()), ("h".into(), "w*2".into())]);
    for dim in ["width", "height"] {
        d.recipe.features[0].expr.insert(dim.into(), "w".into());
    }
    d.recipe.features[1].expr.insert("distance".into(), "h".into());
    assert_eq!(d.recompute().unwrap()[0].volume, 2000.);
    let bytes = d.encode();
    for (k, v) in [("w", "h"), ("h", "unknown"), ("invalid", "1/0")] {
        d.checkpoint();
        d.recipe.variables.insert(k.into(), v.into());
        assert!(d.recompute().is_err());
        assert!(d.undo());
        assert_eq!(bytes, d.encode());
    }
    d.checkpoint();
    d.recipe.features[0].expr.insert("unknown".into(), "2".into());
    assert!(d.recompute().is_err());
    assert!(d.undo());
    let fresh = Document::decode(&bytes).unwrap();
    assert_eq!(fresh.recipe, d.recipe);
    assert_eq!(fresh.recompute().unwrap()[0].volume, 2000.);
}
#[test]
fn short_framed_record_preserves_following_features() {
    let mut d = solid(
        Feature { name: "Sk1".into(), ..Default::default() },
        Feature {
            kind: CadFeatureType::Extrude,
            distance: 5.,
            coordsys_face_kind: 777,
            coordsys_face_edges: 888,
            ..Default::default()
        },
    );
    d.recipe.features.push(Feature { name: "Sk2".into(), ..Default::default() });
    let mut b = d.encode();
    let offset = 12 + u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
    let size = u32::from_le_bytes(b[offset..offset + 4].try_into().unwrap()) as usize;
    let end = offset + 4 + size;
    let pos = b[offset + 4..end].windows(4).position(|x| x == 888i32.to_le_bytes()).unwrap();
    b[offset..offset + 4].copy_from_slice(&(pos as u32).to_le_bytes());
    b.drain(offset + 4 + pos..end);
    let fresh = Document::decode(&b).unwrap();
    d.recipe.features[1].coordsys_face_edges = -1;
    assert_eq!(fresh.recipe, d.recipe);
    for version in [1u32, 2, 3, 7] {
        b[..4].copy_from_slice(&version.to_le_bytes());
        assert!(Document::decode(&b).is_err())
    }
}

// The IDs follow the pinned TEST_CASE order, including the hidden fixture
// generator. Unported rows never contribute to the numerator.
#[test]
fn upstream_table() {
    use CadFeatureType::*;
    use std::f64::consts::PI;
    let cases = include_str!("document.tsv");
    let mut passed = 0;
    for line in cases.lines() {
        let (id, title) = line.split_once('\t').unwrap();
        let id = id.parse::<usize>().unwrap();
        let box_doc = || solid(Feature::default(), Feature { kind: Extrude, ..Default::default() });
        let rect = |x: f64, y: f64| {
            let a = [[-x, -y], [x, -y], [x, y], [-x, y]];
            (0..4).map(|i| SketchEntity { p0: a[i], p1: a[(i + 1) % 4], ..Default::default() }).collect::<Vec<_>>()
        };
        let circle =
            |x, radius| SketchEntity { kind: EntityType::Circle, center: [x, 0.], radius, ..Default::default() };
        let mut d = box_doc();
        match id {
            1 | 2 => {
                if id == 1 {
                    d.recipe.features[0].profile =
                        SketchProfile { closed: true, points: vec![[-10., -10.], [10., -10.], [10., 10.], [-10., 10.]] }
                }
                d.recipe.features[1].distance = 5.;
                let b = d.recompute().unwrap();
                assert_eq!(b[0].volume, 2000.);
                check_mesh(&b[0]);
            }
            3 => {
                let d = Document::default();
                let b = d
                    .preview(Feature {
                        kind: Extrude,
                        distance: 4.,
                        profile: SketchProfile { points: vec![[0., 0.], [10., 0.], [5., 8.66]], closed: true },
                        ..Default::default()
                    })
                    .unwrap();
                assert!(!b[0].triangles.is_empty());
                assert!(d.recipe.features.is_empty());
            }
            4 => rough_quad_to_rectangle(),
            5 | 7 => {
                let (x, y) = if id == 5 { (10., 10.) } else { (15., 8.) };
                d.recipe.features[0].entities = rect(x, y);
                d.recipe.features[1].distance = 5.;
                let b = d.recompute().unwrap().remove(0);
                check_mesh(&b);
                assert_eq!(b.bounds(), [[-x, -y, 0.], [x, y, 5.]]);
                if id == 5 {
                    d.recipe.features[0].entities = vec![circle(0., 10.)];
                    let b = d.recompute().unwrap().remove(0);
                    check_mesh(&b);
                    assert_eq!(b.bounds(), [[-10., -10., 0.], [10., 10., 5.]]);
                }
            }
            8 => {
                let mut entities = vec![];
                for sign in [1., -1.] {
                    let p = [10. * sign, 5. * sign];
                    entities.push(SketchEntity { p0: [-p[0], p[1]], p1: p, ..Default::default() });
                    entities.push(SketchEntity {
                        kind: EntityType::Arc,
                        center: [p[0], 0.],
                        radius: 5.,
                        p0: p,
                        p1: [p[0], -p[1]],
                        start_angle: sign * PI / 2.,
                        end_angle: sign * PI / 2. - PI,
                        ..Default::default()
                    });
                }
                d.recipe.features[0].entities = entities;
                d.recipe.features[1].distance = 4.;
                let b = d.recompute().unwrap().remove(0);
                check_mesh(&b);
                assert!((b.bounds()[1][0] - 15.).abs() < 0.5);
                assert_eq!(b.bounds()[1][1..], [5., 4.]);
                assert!((b.volume - (200. + PI * 25.) * 4.).abs() < 1e-7);
            }
            11 => {
                for (kind, value, expected) in [(Radius, 8., 8.), (Diameter, 20., 10.)] {
                    let mut f = Feature {
                        entities: vec![circle(0., 3.)],
                        entity_constraints: vec![SketchEntityConstraintDef {
                            kind,
                            ea: 0,
                            value,
                            ..Default::default()
                        }],
                        ..Default::default()
                    };
                    f.solve_sketch().unwrap();
                    assert_eq!(f.entities[0].radius, expected);
                }
                concentric_and_diameter();
            }
            22 => {
                d.recipe.features[0].entities = rect(5., 5.);
                d.recipe.features.push(Feature { kind: Pattern, ..Default::default() });
                let b = d.recompute().unwrap().remove(0);
                check_mesh(&b);
                assert_eq!(b.volume, 3000.);
                for e in &mut d.recipe.features[0].entities {
                    e.p0[0] += 30.;
                    e.p1[0] += 30.;
                }
                d.recipe.features[2].pattern_circular = true;
                d.recipe.features[2].pattern_count = 4;
                let b = d.recompute().unwrap().remove(0);
                check_mesh(&b);
                assert_eq!(b.volume, 4000.);
            }
            37 => {
                d.recipe.features[1].distance = 20.;
                d.recipe.features.push(Feature {
                    kind: Mirror,
                    plane: SketchPlane { normal: [0., 1., 0.], y_axis: [0., 0., 1.], ..Default::default() },
                    ..Default::default()
                });
                let back = Document::decode(&d.encode()).unwrap();
                assert_eq!(back.recipe, d.recipe);
                let b = back.recompute().unwrap();
                assert_eq!(b.len(), 2);
                check_mesh(&b[1]);
                assert_eq!(b[1].volume, 8000.);
            }
            6 => construction_round_trip_and_history(),
            12 => point_on_line_maintains_side_and_center(),
            26 => {
                use standards::*;
                assert!(threads().count() > 40);
                for s in threads() {
                    assert!(s.major > 0. && s.pitch > 0. && s.minor() > 0. && s.minor() < s.major);
                    assert_eq!(s.depth(), 0.6134 * s.pitch);
                }
                let m = find("M6").unwrap();
                assert_eq!((m.major, m.pitch, m.series), (6., 1., Series::MetricCoarse));
                assert!(!m.imperial());
                assert!((m.minor() - 4.9175).abs() < 1e-9);
                assert_eq!(find("M3").unwrap().pitch, 0.5);
                let q = find("1/4-20 UNC").unwrap();
                assert_eq!((q.major, q.pitch, q.series), (6.35, 1.27, Series::Unc));
                assert!(q.imperial());
                let fine = find("1/4-28 UNF").unwrap();
                assert_eq!(fine.major, 6.35);
                assert_eq!(fine.pitch, 25.4 / 28.);
                assert!(fine.pitch < q.pitch);
                assert!(find("M7.3 bogus").is_none())
            }
            42 | 51 | 54 | 55 | 187 => {
                if matches!(id, 54 | 55) {
                    d.recipe.features[0].height = 10.;
                    d.recipe.features[1].distance = 5.;
                }
                d.recipe.features.push(Feature {
                    kind: Fillet,
                    dressup_size: if matches!(id, 54 | 55) { 1. } else { 2. },
                    ..Default::default()
                });
                let original = d.recompute().unwrap();
                check_mesh(&original[0]);
                if matches!(id, 42 | 51) {
                    let mut s = Feature { entities: vec![circle(0., 8.)], ..Default::default() };
                    s.plane.normal = [0., 1., 0.];
                    s.plane.y_axis = [0., 0., 1.];
                    d.recipe
                        .features
                        .extend([s, Feature { kind: Extrude, sketch_ref: 3, distance: 6., ..Default::default() }]);
                    let b = d.recompute().unwrap();
                    assert_eq!(b.len(), 2);
                    let bytes = d.encode();
                    let fresh = Document::decode(&bytes).unwrap();
                    assert_eq!(fresh.encode(), bytes);
                    let again = fresh.recompute().unwrap();
                    assert_eq!(again.len(), b.len());
                    for (a, z) in b.iter().zip(again) {
                        assert!((a.signed_mesh_volume() / z.signed_mesh_volume() - 1.).abs() < 1e-6);
                    }
                } else if matches!(id, 54 | 55) {
                    if id == 55 {
                        d = Document::decode(&d.encode()).unwrap();
                    }
                    d.recipe.features[1].distance = 12.;
                    let b = d.recompute().unwrap();
                    assert_eq!(b.len(), 1);
                    assert!(b[0].bounds()[1][2] > original[0].bounds()[1][2] + 1.);
                    d.recipe.features[0].width = 30.;
                    let c = d.recompute().unwrap();
                    assert!(c[0].bounds()[1][0] > b[0].bounds()[1][0] + 1.);
                }
            }
            43..=47 | 144 => {
                let mut b = d.encode();
                b[..4].copy_from_slice(&if id == 43 { 7u32 } else { 2u32 }.to_le_bytes());
                let data: &[u8] = match id {
                    45 => b"this is not a valid cereal blob",
                    46 => b"",
                    _ => &b,
                };
                assert!(!Document::decode(data).unwrap_err().is_empty());
                if id == 47 {
                    for bad in [&7u32.to_le_bytes()[..], b"not a valid blob", b""] {
                        assert!(!Document::decode(bad).unwrap_err().is_empty())
                    }
                }
                if id == 144 {
                    assert!(Document::decode(&b).unwrap_err().contains("older version"))
                }
            }
            52 => short_framed_record_preserves_following_features(),
            76..=79 | 81 => {
                let mut f = Feature {
                    kind: Transform,
                    target_body: 0,
                    xf_translate: [5., 0., 0.],
                    xf_copy: id == 78,
                    ..Default::default()
                };
                if id == 77 {
                    f.xf_translate = [0.; 3];
                    f.xf_angle_deg = 90.;
                }
                if id == 79 {
                    f.xf_angle_deg = 45.;
                    f.xf_axis = [0.; 3];
                }
                if id == 81 {
                    f.xf_translate = [3., 4., 5.];
                    f.xf_axis = [0., 1., 0.];
                    f.xf_pivot = [1., 2., 3.];
                    f.xf_angle_deg = 37.;
                    f.xf_copy = true;
                }
                d.checkpoint();
                d.recipe.features.push(f.clone());
                if id == 79 {
                    assert!(d.recompute().unwrap_err().contains("axis"))
                } else {
                    let b = d.recompute().unwrap();
                    assert_eq!(b.len(), 1 + usize::from(f.xf_copy));
                    if id == 81 {
                        let fresh = Document::decode(&d.encode()).unwrap();
                        assert_eq!(fresh.recipe.features[2], f);
                        assert_eq!(fresh.recompute().unwrap().len(), b.len());
                    } else {
                        let last = b.last().unwrap();
                        check_mesh(last);
                        assert_eq!(last.volume, 4000.);
                        let [a, z] = last.bounds();
                        assert!((z[0] - a[0] - 20.).abs() < 1e-8 && (z[1] - a[1] - 20.).abs() < 1e-8);
                        if id != 77 {
                            assert_eq!(a, [-5., -10., 0.]);
                            if id == 78 {
                                assert_eq!(b[0].bounds()[0], [-10., -10., 0.]);
                            }
                        }
                    }
                    assert!(d.undo());
                    assert_eq!(d.recompute().unwrap().len(), 1);
                }
            }
            112 | 113 | 115 => {
                d.recipe.features[0].width = 30.;
                d.recipe.features[0].height = 30.;
                d.recipe.features[1].distance = 15.;
                let mut hole = Feature {
                    kind: Hole,
                    hole_through: false,
                    hole_depth: 10.,
                    hole_diameter: 6.,
                    ..Default::default()
                };
                d.recipe.features.push(hole.clone());
                let plain = d.recompute().unwrap().remove(0);
                check_mesh(&plain);
                assert!(plain.volume < 13500.);
                hole.hole_style = if id == 113 { 2 } else { 1 };
                hole.hole_standard = "M6".into();
                hole.hole_cbore_diameter = 11.;
                hole.hole_cbore_depth = 6.;
                hole.hole_csink_diameter = 12.;
                d.recipe.features[2] = hole;
                let b = d.recompute().unwrap().remove(0);
                check_mesh(&b);
                assert!(b.volume < plain.volume);
                if id == 115 {
                    let back = Document::decode(&d.encode()).unwrap();
                    assert_eq!(back.recipe, d.recipe);
                    assert_eq!(back.recompute().unwrap()[0].volume, b.volume);
                }
            }
            114 => {
                let h = standards::hole("M6", 0).unwrap();
                assert_eq!(h.hole_diameter, 6.6);
                assert_eq!(h.hole_standard, "M6");
                assert!(standards::hole("M999", 0).unwrap_err().contains("standard"));
            }
            116 => variables_drive_a_box_and_undo_rolls_back_errors(),
            117 => {
                d.recipe.features[0].shape = SketchShape::Circle;
                for (expr, name, radius) in [("sqrt(16)+abs(-2)", "r", 6.), ("max(3, pi)", "r", PI), ("5", "d", 10.)] {
                    d.recipe.variables = Variables::from([("r".into(), expr.into()), ("d".into(), "r*2".into())]);
                    d.recipe.features[0].expr.insert("radius".into(), name.into());
                    d.recompute().unwrap();
                    assert!((d.recipe.evaluated().unwrap()[0].radius - radius).abs() < 1e-6);
                }
            }
            121 | 122 => {
                let key = if id == 121 {
                    d.recipe.variables.insert("w".into(), "20".into());
                    d.recipe.features[0].expr.insert("width".into(), "w".into());
                    "w"
                } else {
                    "bogus"
                };
                d.recompute().unwrap();
                d.checkpoint();
                d.recipe.variables.insert(key.into(), "missing".into());
                assert!(d.recompute().is_err());
                assert!(d.undo());
                assert_eq!(d.recipe.variables.get(key).map(String::as_str), (id == 121).then_some("20"));
                d.recompute().unwrap();
            }
            123 => {
                d.recipe.variables = Variables::from([("w".into(), "10".into()), ("h".into(), "w*2".into())]);
                d.recipe.features[0].expr.insert("width".into(), "w".into());
                d.recipe.features[1].expr.insert("distance".into(), "h".into());
                let mut restored = Document::decode(&d.encode()).unwrap();
                assert_eq!(restored.recipe, d.recipe);
                restored.recipe.variables.insert("w".into(), "15".into());
                assert_eq!(restored.recompute().unwrap()[0].volume, 9000.);
            }
            192 => {
                let f=Feature{text_string:"AB".into(),text_font:"sample.ttf".into(),text_height:5.,imported_regions:import::svg(br#"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="48"><rect width="96" height="48"/></svg>"#,1.).unwrap(),..Default::default()};
                d.recipe.features = vec![f.clone()];
                d.recompute().unwrap();
                assert_eq!(Document::decode(&d.encode()).unwrap().recipe.features, vec![f]);
            }
            118..=120 => {
                let (field, expr, expected) = match id {
                    118 => ("width", "a", "cycle"),
                    119 => ("nope", "1", "unknown parameter"),
                    _ => ("width", "x", "unknown identifier"),
                };
                if id == 118 {
                    d.recipe.variables = Variables::from([("a".into(), "b".into()), ("b".into(), "a".into())])
                } else if id == 120 {
                    d.recipe.variables.insert("x".into(), "y+1".into());
                }
                d.recipe.features[0].expr.insert(field.into(), expr.into());
                assert!(d.recompute().unwrap_err().contains(expected));
            }
            180..=184 | 204..=206 => {
                let mut e = rect(20., 15.);
                let mut h = 10.;
                let area = match id {
                    180 => {
                        e.push(circle(0., 5.));
                        1200. - 25. * PI
                    }
                    181 => {
                        e.extend([circle(-5., 3.), circle(5., 3.)]);
                        1200. - 18. * PI
                    }
                    182 => {
                        h = 5.;
                        e = vec![circle(0., 8.)];
                        64. * PI
                    }
                    183 => {
                        e = rect(10., 10.);
                        400.
                    }
                    184 | 205 => {
                        let (x, r) = if id == 184 { (10., 5.) } else { (50., 20.) };
                        e = vec![circle(-x, r), circle(x, r)];
                        0.
                    }
                    _ => {
                        e = rect(60., 80.);
                        e.push(circle(0., 30.));
                        19200. - 900. * PI
                    }
                };
                if id >= 204 {
                    d.recipe.features.remove(0);
                    let op = &mut d.recipe.features[0];
                    op.sketch_ref = -1;
                    op.entities = e;
                    if id == 206 {
                        op.plane.normal[2] = -1.
                    }
                } else {
                    d.recipe.features[0].entities = e;
                    d.recipe.features[1].distance = h;
                }
                if area == 0. {
                    assert!(d.recompute().unwrap_err().contains("disjoint"))
                } else {
                    let b = d.recompute().unwrap();
                    assert_eq!(b.len(), 1);
                    assert!((b[0].volume - area * h).abs() < 1e-6);
                    assert!((b[0].signed_mesh_volume() / (area * h) - 1.).abs() < 0.01);
                }
            }
            195 => {
                d.recipe.features.push(Feature { kind: Fillet, dressup_edges: vec![0, 9999], ..Default::default() });
                assert!(!d.recompute().unwrap_err().is_empty());
            }
            207 => {
                d.recipe.features.truncate(1);
                d.recipe.features[0].entities = rect(10., 10.);
                d.recipe.features[0].name = "Profile".into();
                assert!(d.recompute().unwrap().is_empty());
                let mut fresh = Document::decode(&d.encode()).unwrap();
                assert_eq!(fresh.recipe, d.recipe);
                assert!(fresh.recompute().unwrap().is_empty());
                fresh.recipe.features.push(Feature {
                    kind: Extrude,
                    distance: 0.,
                    sketch_ref: 0,
                    ..Default::default()
                });
                assert!(fresh.recompute().is_err())
            }
            217 => {
                d.recipe.variables.insert("w".into(), "12".into());
                d.clear();
                assert!(d.recipe.variables.is_empty());
            }
            _ => continue,
        }
        passed += 1;
        println!("{id} {title}");
    }
    println!("CadDocument {passed}/{} cases", cases.lines().count());
}

#[test]
fn inference_priority_and_join() {
    use inference::{Kind, axis, relations, snap};
    let lines = [
        SketchEntity { p0: [0.1, 0.], p1: [10., 0.], ..Default::default() },
        SketchEntity { p0: [10., 0.], p1: [10.1, 5.], ..Default::default() },
    ];
    assert_eq!(snap(&lines, [0., 0.], 0.2, true).unwrap().kind, Kind::Endpoint);
    assert_eq!(snap(&lines, [5., 0.], 0.2, true).unwrap().kind, Kind::Midpoint);
    let hit = snap(&lines, [7., 0.1], 0.2, true).unwrap();
    assert_eq!(hit.kind, Kind::OnEdge);
    assert!((hit.point[0] - 7.).abs() <= f64::EPSILON * 7. && hit.point[1] == 0.);
    assert_eq!(axis(lines[1].p0, lines[1].p1), Some(Vertical));
    assert_eq!(relations(&lines, 1, 0.01)[0].kind, Perpendicular);
}

#[test]
fn concave_pad_preserves_sketch_order() {
    let points = vec![[0., 0.], [12., 0.], [12., 3.], [4., 3.], [4., 10.], [0., 10.]];
    for flip in [false, true] {
        for clockwise in [false, true] {
            let mut ring = points.clone();
            if clockwise {
                ring.reverse();
            }
            let sk = Feature { profile: SketchProfile { points: ring.clone(), closed: true }, ..Default::default() };
            let d = solid(sk, Feature { kind: CadFeatureType::Extrude, distance: 5., flip, ..Default::default() });
            let body = &d.recompute().unwrap()[0];
            check_mesh(body);
            assert_eq!(body.volume, 320.);
            assert_eq!(body.triangles.len(), 20);
            if !flip && !clockwise {
                // CadDocument::display_mesh, in lower then upper sketch vertex indices.
                assert_eq!(
                    &body.triangles[12..],
                    &[[5, 3, 0], [1, 0, 3], [4, 3, 5], [2, 1, 3], [11, 6, 9], [7, 9, 6], [10, 11, 9], [8, 9, 7]]
                );
            }
            let face = body.triangles[0].map(|i| body.vertices[i as usize]);
            assert_eq!(face[0], [ring[1][0], ring[1][1], 0.]);
            assert_eq!(
                face[if flip == clockwise { 1 } else { 2 }],
                [ring[0][0], ring[0][1], if flip { -5. } else { 5. }]
            );
        }
    }
}

#[test]
fn invalid_pad_cannot_leave_open_walls() {
    for points in [
        vec![[0., 0.], [12., 8.], [0., 8.], [5., 0.]],
        vec![[0., 0.], [10., 0.], [5., 0.], [10., 5.], [0., 5.]],
        vec![[0., 0.], [5., 0.], [5., 0.], [5., 5.], [0., 5.]],
    ] {
        let sk = Feature { profile: SketchProfile { points, closed: true }, ..Default::default() };
        assert!(solid(sk, Feature { kind: CadFeatureType::Extrude, ..Default::default() }).recompute().is_err());
    }
}

#[test]
fn two_sided_pads_share_the_sketch_plane() {
    let ring = vec![[0., 0.], [12., 0.], [12., 3.], [4., 3.], [4., 10.], [0., 10.]];
    for (end, lo, hi) in [(ExtrudeEnd::Symmetric, -2.5, 2.5), (ExtrudeEnd::TwoSided, -3., 5.)] {
        let sk = Feature { profile: SketchProfile { points: ring.clone(), closed: true }, ..Default::default() };
        let d = solid(
            sk,
            Feature {
                kind: CadFeatureType::Extrude,
                extrude_end: end,
                distance: 5.,
                distance2: 3.,
                ..Default::default()
            },
        );
        let body = &d.recompute().unwrap()[0];
        check_mesh(body);
        assert_eq!(body.triangles.len(), 32);
        assert_eq!(body.volume, 64. * (hi - lo));
        assert_eq!(body.triangles[0].map(|i| body.vertices[i as usize]), [[12., 0., 0.], [0., 0., hi], [0., 0., 0.]]);
        assert_eq!(body.triangles[6].map(|i| body.vertices[i as usize]), [[12., 0., 0.], [0., 0., 0.], [0., 0., lo]]);
    }
}

#[test]
fn fused_pad_end_rings_are_available_to_following_features() {
    for feature in [
        Feature { kind: CadFeatureType::Hole, hole_diameter: 3., ..Default::default() },
        Feature { kind: CadFeatureType::Fillet, dressup_size: 1., ..Default::default() },
    ] {
        let mut doc = solid(
            Feature::default(),
            Feature {
                kind: CadFeatureType::Extrude,
                extrude_end: ExtrudeEnd::Symmetric,
                distance: 10.,
                ..Default::default()
            },
        );
        doc.recipe.features.push(feature);
        let body = &doc.recompute().unwrap()[0];
        assert_eq!(body.bounds(), [[-10., -10., -5.], [10., 10., 5.]]);
        assert!(body.volume < 4000.);
        check_mesh(body);
    }
}

#[test]
fn wall_height_sampling_selects_the_reference_diagonal() {
    let points = vec![[10., 62.], [10., 23.], [50., 23.], [50., 0.], [0., 0.], [0., 62.]];
    let doc = solid(
        Feature { profile: SketchProfile { points, closed: true }, ..Default::default() },
        Feature {
            kind: CadFeatureType::Extrude,
            extrude_end: ExtrudeEnd::TwoSided,
            distance: 5.,
            distance2: 3.,
            ..Default::default()
        },
    );
    let body = &doc.recompute().unwrap()[0];
    assert_eq!(body.triangles[14].map(|i| body.vertices[i as usize]), [[10., 62., -3.], [0., 62., -3.], [0., 62., 0.]]);
}

#[test]
fn imported_art_uses_symmetric_depth_even_for_two_sided() {
    let mut d = Document::default();
    d.recipe.features.push(Feature {
        imported_regions: vec![vec![
            vec![[0., 0.], [12., 0.], [12., 10.], [0., 10.]],
            vec![[2., 2.], [2., 4.], [6., 4.], [6., 2.]],
        ]],
        ..Default::default()
    });
    for (end, lo, hi, count) in [
        (ExtrudeEnd::Blind, -6., 0., 32),
        (ExtrudeEnd::Symmetric, -3., 3., 48),
        (ExtrudeEnd::TwoSided, -3., 3., 48),
        (ExtrudeEnd::ThroughAll, -50000., 50000., 48),
    ] {
        d.recipe.features.push(Feature {
            kind: CadFeatureType::Extrude,
            sketch_ref: 0,
            extrude_end: end,
            flip: true,
            distance: 6.,
            distance2: 7.,
            ..Default::default()
        });
        let b = &d.recompute().unwrap()[0];
        assert_eq!(b.bounds(), [[0., 0., lo], [12., 10., hi]]);
        assert_eq!(b.volume, 112. * (hi - lo));
        if end == ExtrudeEnd::ThroughAll {
            assert_eq!(b.reported_volume(), 11199999.999999996);
        }
        assert_eq!(b.triangles.len(), count);
        assert!(b.signed_mesh_volume() > 0.);
        d.recipe.features.pop();
    }
}

#[test]
fn sketch_art_preserves_underlying_edges_after_wire_orientation_repair() {
    let mut d = Document::default();
    d.recipe.features = vec![
        Feature {
            imported_regions: vec![vec![
                vec![[0., 10.], [12., 10.], [12., 0.], [0., 0.], [0., 0.0005], [0., 10.]],
                vec![[6., 2.], [6., 4.], [2., 4.], [2., 2.]],
            ]],
            ..Default::default()
        },
        Feature {
            kind: CadFeatureType::Extrude,
            sketch_ref: 0,
            extrude_end: ExtrudeEnd::TwoSided,
            distance: 6.,
            distance2: 7.,
            ..Default::default()
        },
    ];
    let b = &d.recompute().unwrap()[0];
    let triangle = |i: usize| b.triangles[i].map(|j| b.vertices[j as usize]);
    assert_eq!(b.triangles.len(), 48);
    assert_eq!(triangle(0), [[12., 10., 0.], [0., 10., 0.], [0., 10., 3.]]);
    assert_eq!(triangle(8), [[2., 4., 3.], [0., 0., 3.], [2., 2., 3.]]);
    assert_eq!(triangle(30), [[6., 2., 0.], [2., 2., 0.], [2., 2., 3.]]);
}

#[test]
fn collapsed_glyph_keeps_blind_walls_but_cannot_fuse() {
    let flat = vec![vec![[20., 0.], [21., 0.], [22., 0.], [22., 0.0005]]];
    let rect = vec![vec![[0., 0.], [12., 0.], [12., 10.], [0., 10.]]];
    let mut d = Document::default();
    d.recipe.features = vec![
        Feature { imported_regions: vec![rect, flat], ..Default::default() },
        Feature { kind: CadFeatureType::Extrude, sketch_ref: 0, distance: 6., flip: true, ..Default::default() },
    ];
    let mixed = &d.recompute().unwrap()[0];
    assert_eq!(mixed.volume, 720.);
    assert_eq!(mixed.triangles.len(), 18);
    d.recipe.features[1].extrude_end = ExtrudeEnd::Symmetric;
    let remaining = &d.recompute().unwrap()[0];
    assert_eq!(remaining.triangles.len(), 20);
    assert_eq!(remaining.bounds(), [[0., 0., -3.], [12., 10., 3.]]);
    d.recipe.features[0].imported_regions.remove(0);
    assert!(d.recompute().is_err());
    d.recipe.features[1].extrude_end = ExtrudeEnd::Blind;
    let sheet = &d.recompute().unwrap()[0];
    assert_eq!(sheet.volume, 0.);
    assert_eq!(sheet.triangles.len(), 6);
    assert_eq!(sheet.triangles[0].map(|i| sheet.vertices[i as usize]), [[21., 0., 0.], [20., 0., -6.], [20., 0., 0.]]);
}

#[test]
fn two_sided_pad_mass_follows_occt_face_accumulation() {
    let sk = Feature {
        profile: SketchProfile {
            points: vec![[0., 0.], [12., 0.], [12., 3.], [4., 3.], [4., 10.], [0., 10.]],
            closed: true,
        },
        ..Default::default()
    };
    let d = solid(
        sk,
        Feature {
            kind: CadFeatureType::Extrude,
            extrude_end: ExtrudeEnd::TwoSided,
            distance: -7.,
            distance2: 4.,
            flip: true,
            ..Default::default()
        },
    );
    let pad = &d.recompute().unwrap()[0];
    assert_eq!(pad.volume, 704.);
    assert_eq!(pad.reported_volume(), 703.9999999999999);
}
