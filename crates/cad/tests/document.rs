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
    for kind in [CadFeatureType::Fillet, CadFeatureType::Revolve, CadFeatureType::Boolean] {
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
