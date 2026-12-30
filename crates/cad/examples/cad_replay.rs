use orca_cad::*;
use std::io::BufRead;
fn main() {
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
