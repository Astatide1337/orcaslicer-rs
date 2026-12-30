use orca_cad::*;
use std::io::BufRead;
fn pattern() {
    use std::io::Write;
    let args = std::env::args().skip(2).collect::<Vec<_>>();
    let mut d = Document::default();
    d.recipe.features = vec![
        Feature {
            name: "Sketch".into(),
            width: args[0].parse().unwrap(),
            height: args[1].parse().unwrap(),
            radius: 0.,
            ..Default::default()
        },
        Feature {
            name: "Extrude".into(),
            kind: CadFeatureType::Extrude,
            sketch_ref: 0,
            distance: args[2].parse().unwrap(),
            ..Default::default()
        },
        Feature {
            name: "Pattern".into(),
            kind: CadFeatureType::Pattern,
            pattern_count: args[3].parse().unwrap(),
            pattern_dir: args[4].parse().unwrap(),
            pattern_spacing: args[5].parse().unwrap(),
            pattern_inclusive: true,
            ..Default::default()
        },
    ];
    std::fs::write(&args[6], d.encode()).unwrap();
    let mut out = std::io::stdout().lock();
    let bodies = d.recompute().unwrap();
    assert_eq!(bodies.len(), 1);
    let body = &bodies[0];
    out.write_all(&body.reported_volume().to_le_bytes()).unwrap();
    for &t in &body.triangles {
        for i in t {
            for x in body.vertices[i as usize] {
                out.write_all(&(x as f32).to_le_bytes()).unwrap();
            }
        }
    }
}

fn sketch_input() {
    use std::io::Write;
    let mut doc = Document::default();
    doc.auto_close = std::env::args().nth(2).as_deref() != Some("open");
    for i in 0..128 {
        let r = i as f64 * 0.125 + 1.;
        let mut f = Feature::default();
        let p = [0., -r];
        let q = [3. * r, -r];
        let s = [3. * r, r];
        let t = [0., r];
        let line = |p0, p1| SketchEntity { p0, p1, ..Default::default() };
        let angle = std::f64::consts::FRAC_PI_2;
        let cap = SketchEntity {
            kind: EntityType::Arc,
            center: [3. * r, 0.],
            radius: r,
            p0: q,
            p1: s,
            start_angle: -angle,
            end_angle: angle,
            ..Default::default()
        };
        f.entities = vec![line(p, q), cap, if i % 2 == 0 { line(t, s) } else { line(s, t) }, line(t, p)];
        if i % 3 == 0 {
            f.entities.pop();
        }
        if i % 4 == 0 {
            f.entities.reverse();
        }
        for kind in
            [EntityType::Point, EntityType::Circle, EntityType::Ellipse, EntityType::EllipseArc, EntityType::BSpline]
        {
            let mut e = SketchEntity {
                kind,
                p0: p,
                p1: t,
                center: [0., 0.],
                construction: i % 2 == 0,
                radius: r,
                rminor: r / 2.,
                rotation: r / 5.,
                start_angle: -angle,
                end_angle: angle,
                ..Default::default()
            };
            if kind == EntityType::BSpline {
                e.ctrl = vec![p, q, s, t];
            }
            f.entities.push(e);
        }
        f.entities.extend([line([100., 0.], [110., 0.]), line([110.0005, 0.], [110.0005, 10.])]);
        doc.recipe.features.push(f);
    }
    std::io::stdout().write_all(&doc.encode()).unwrap();
}

fn sketch_ops() {
    use std::io::Write;
    let bytes = std::fs::read(std::env::args_os().nth(2).unwrap()).unwrap();
    let mut doc = Document::decode(&bytes).unwrap();
    assert_eq!(doc.encode(), bytes);
    assert_eq!(doc.recipe.features.len(), 128);
    let mut lines = std::io::stdin().lines();
    for f in &mut doc.recipe.features {
        let args: Vec<f64> = lines.next().unwrap().unwrap().split_whitespace().map(|s| s.parse().unwrap()).collect();
        let [ax, ay, bx, by, d] = args[..] else { panic!() };
        let shifted = offset_entities(&f.entities, d, doc.auto_close);
        f.entities = mirror_entities(std::mem::take(&mut f.entities), [ax, ay], [bx, by]);
        f.entities.extend(shifted);
    }
    assert!(lines.next().is_none());
    std::io::stdout().write_all(&doc.encode()).unwrap();
}

fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--sketch-input")) {
        return sketch_input();
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--sketch-ops")) {
        return sketch_ops();
    }

    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--pattern")) {
        return pattern();
    }
    if let Some(path) = std::env::args_os().nth(1) {
        use std::io::Write;
        let bytes = std::fs::read(path).unwrap();
        let d = Document::decode(&bytes).unwrap();
        std::io::stdout().write_all(&d.encode()).unwrap();
        return;
    }
    for line in std::io::stdin().lock().lines() {
        let args: Vec<f64> = line.unwrap().split_whitespace().map(|s| s.parse().unwrap()).collect();
        let [k, x, y, w, h, z] = args[..] else { panic!() };
        let mut d = Document::default();
        d.checkpoint();
        let mut f = Feature { name: "base".into(), ..Default::default() };
        f.plane.origin = [x, y, 0.];
        match k as u8 {
            0 | 1 | 4 | 5 => {
                if k == 1. {
                    f.shape = SketchShape::Circle;
                }
                f.width = w;
                f.height = h;
                f.radius = w;
            }
            2 => f.profile = SketchProfile { points: vec![[0., 0.], [w, 0.], [w, h], [0., h]], closed: true },
            _ => {
                f.entities = vec![
                    SketchEntity { p1: [w, h], construction: true, ..Default::default() },
                    SketchEntity { kind: EntityType::Circle, radius: w, ..Default::default() },
                ]
            }
        }
        d.recipe.features.push(f);
        d.recipe.variables.insert("length".into(), "12".into());
        d.checkpoint();
        d.recipe.features.push(Feature {
            kind: CadFeatureType::Extrude,
            name: "pad".into(),
            sketch_ref: 0,
            distance: z,
            ..Default::default()
        });
        if k >= 4. {
            let rounded = k == 4.;
            d.recipe.features.push(Feature {
                kind: if rounded { CadFeatureType::Fillet } else { CadFeatureType::Chamfer },
                name: if rounded { "Fillet" } else { "Chamfer" }.into(),
                dressup_size: 2.,
                dressup_edge: 0,
                dressup_edges: vec![0, 1, 4, 7],
                ..Default::default()
            });
            d.recipe.features.push(Feature {
                kind: CadFeatureType::Hole,
                name: "Hole".into(),
                hole_diameter: 6.,
                hole_through: true,
                plane: d.recipe.features[0].plane.clone(),
                ..Default::default()
            });
        }
        assert!(d.undo() && d.redo());
        let bytes = d.encode();
        assert_eq!(Document::decode(&bytes).unwrap().encode(), bytes);
        for b in bytes {
            print!("{b:02x}")
        }
        let mut p = [[x, y], [x + w, y + h]];
        solve(
            &mut p,
            &[SketchConstraintDef { kind: SketchConstraintType::Horizontal, a: 0, b: 1, ..Default::default() }],
        )
        .unwrap();
        println!(" {} {} {}", p[0][1], p[1][1], d.recompute().unwrap()[0].reported_volume());
    }
}
