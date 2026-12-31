//! GLCanvas3D::SequentialPrintClearance: the room that objects printed one by one need around them.
use super::*;
use orca_config::enums::PrintSequence;
use orca_geometry::{ExPolygon, MultiPoint, Point, Polygon, Scale, union_ex};
use orca_slicer::print::Print;

/// What the Prepare view draws.
#[derive(Clone, Default)]
pub(crate) struct Shown {
    /// The plate and the revision this was made for, and whether something was held then.
    key: (u64, usize, bool, bool),
    scale: Option<Scale>,
    outlines: Vec<Polygon>,
    /// Filled after an edit that leaves the plate unprintable, only lines while moving.
    fill: bool,
    /// Outlines of copies that are too tall, and the height they may have.
    heights: Vec<(Polygon, f32)>,
    /// From the start of a drag: each copy with its outline, height and place.
    held: Vec<(usize, usize, Polygon, f64, [f64; 2])>,
}

/// Clearance geometry from the settled validation snapshot.
pub(super) struct Settled {
    pub scale: Scale,
    pub outlines: Vec<Polygon>,
    pub heights: Vec<(Polygon, f32)>,
}

/// The current plate as a print, when its objects print one by one.
fn plate_print(scene: &scene::Scene) -> Option<Print> {
    let plate = &scene.plates.plates[scene.current];
    let mut config = scene.config.clone();
    config.apply(&plate.config, false).ok()?;
    if config.enumeration("print_sequence") != Some(PrintSequence::ByObject) {
        return None;
    }
    let mut model = scene.model.clone();
    for (i, object) in model.objects.iter_mut().enumerate() {
        for (k, instance) in object.instances.iter_mut().enumerate() {
            instance.printable &= plate.contain_instance((i, k));
        }
    }
    let mut print = Print::default();
    print.settings.origin = plate.origin;
    print.apply(model, config).ok()?;
    Some(print)
}

fn place(scene: &scene::Scene, object: usize, instance: usize) -> [f64; 2] {
    let [x, y, _] = scene.model.objects[object].instances[instance].transform.offset();
    [x, y]
}

/// sequential_clearance_height_polygons: the last copy may reach the top, one that a later copy passes in Y has to
/// stay below the rod and the others below the lid.
fn too_tall(copies: &[(Polygon, f64)], [top, lid, rod]: [f64; 3]) -> Vec<(Polygon, f32)> {
    let y = |p: &Polygon| p.points.iter().fold((i64::MAX, i64::MIN), |(low, high), p| (low.min(p.y), high.max(p.y)));
    copies
        .iter()
        .enumerate()
        .filter_map(|(k, (p, tall))| {
            let (low, high) = y(p);
            let height = if k + 1 == copies.len() {
                top
            } else if copies[k + 1..].iter().any(|(next, _)| high.min(y(next).1) > low.max(y(next).0)) {
                rod
            } else {
                lid
            };
            (height < *tall).then(|| (p.clone(), height as f32))
        })
        .collect()
}

/// Brings `scene.clearance` up to date and says whether the view has to be drawn again.
pub(crate) fn update(scene: &mut scene::Scene, revision: u64, held: bool, settled: Option<&Settled>) -> bool {
    let key = (revision, scene.current, held, !held && settled.is_some());
    if scene.clearance.key == key {
        return false;
    }
    let old = std::mem::take(&mut scene.clearance);
    let mut new = Shown { key, ..Default::default() };
    if held {
        if old.key.2 && old.key.1 == scene.current {
            (new.held, new.scale) = (old.held, old.scale);
        } else if let Some(print) = plate_print(scene) {
            new.scale = Some(print.settings.scale);
            new.held = print
                .clearance_outlines()
                .into_iter()
                .map(|(o, i, p, tall)| (o, i, p, tall, place(scene, o, i)))
                .collect();
        }
        if let Some(s) = new.scale {
            let copies: Vec<_> = new
                .held
                .iter()
                .map(|(o, i, outline, tall, from)| {
                    let to = place(scene, *o, *i);
                    let mut p = outline.clone();
                    p.translate(Point::new(s.scaled(to[0] - from[0]), s.scaled(to[1] - from[1])));
                    (p, *tall)
                })
                .collect();
            let limits = ["printable_height", "extruder_clearance_height_to_lid", "extruder_clearance_height_to_rod"]
                .map(|key| scene.config.float(key).unwrap_or_default());
            new.heights = too_tall(&copies, limits);
            new.outlines = copies.into_iter().map(|c| c.0).collect();
        }
    } else if let Some(settled) = settled {
        new.scale = Some(settled.scale);
        new.outlines.clone_from(&settled.outlines);
        new.heights.clone_from(&settled.heights);
        new.fill = true;
    }
    let changed = !old.outlines.is_empty() || !old.heights.is_empty() || !new.outlines.is_empty();
    scene.clearance = new;
    changed
}

/// The triangles for the pipeline of the plates, after all objects so that they show through.
pub(crate) fn draw(scene: &scene::Scene, data: &mut Vec<[f32; 9]>) {
    let shown = &scene.clearance;
    let Some(s) = shown.scale else { return };
    let [r, g, b, a] = if shown.fill { [0.7, 0.7, 1., 0.5] } else { [0.75, 0.75, 0.75, 0.75] };
    let mut push = |x: f64, y: f64, z: f32, [r, g, b, a]: [f32; 4]| {
        data.push([x as f32, y as f32, z, r, g, b, 4. + a, 0., 0.]);
    };
    let mut fill = |areas: &[ExPolygon], z: f32, color| {
        for [x, y] in orca_geometry::triangulate_expolygons_2d(areas, false, s) {
            push(x, y, z, color);
        }
    };
    if shown.fill {
        fill(&union_ex(&shown.outlines), 0.0125, [0.8, 0.8, 1., 0.5]);
    }
    for (outline, height) in &shown.heights {
        fill(&[ExPolygon { contour: outline.clone(), holes: vec![] }], *height, [r, g, b, a]);
    }
    // Lines are drawn as strips, because the pipeline knows triangles only.
    for outline in &shown.outlines {
        for (at, p) in outline.points.iter().enumerate() {
            let q = outline.points[(at + 1) % outline.points.len()];
            let (p, q) = ([s.unscaled(p.x), s.unscaled(p.y)], [s.unscaled(q.x), s.unscaled(q.y)]);
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            let length = dx.hypot(dy);
            if length == 0. {
                continue;
            }
            let (x, y) = (-dy / length * 0.25, dx / length * 0.25);
            let corner = |p: [f64; 2], side: f64| [p[0] + side * x, p[1] + side * y];
            for [x, y] in [corner(p, -1.), corner(q, -1.), corner(q, 1.), corner(p, -1.), corner(q, 1.), corner(p, 1.)]
            {
                push(x, y, 0.025, [r, g, b, a]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The cases of tests/slic3rutils/test_sequential_clearance.cpp.
    #[test]
    fn height_limits() {
        let copy = |x: i64, y: i64, tall: f64| {
            let p = [(x, y), (x + 5, y), (x + 5, y + 10), (x, y + 10)].map(|(x, y)| Point::new(x, y));
            (Polygon::new(p.to_vec()), tall)
        };
        let limits = |copies: &[(Polygon, f64)]| -> Vec<f32> {
            too_tall(copies, [200., 30., 10.]).into_iter().map(|h| h.1).collect()
        };
        assert_eq!(limits(&[copy(20, 0, 50.), copy(0, -20, 50.)]), [30.]);
        assert_eq!(limits(&[copy(20, 0, 50.), copy(10, 8, 50.), copy(0, 16, 50.)]), [10., 10.]);
        for (next, height) in [(9, 10.), (10, 30.), (11, 30.)] {
            assert_eq!(limits(&[copy(0, 0, 50.), copy(20, next, 50.)]), [height]);
        }
        assert!(limits(&[copy(0, 0, 200.)]).is_empty());
        assert_eq!(limits(&[copy(0, 0, 201.)]), [200.]);
    }
    #[test]
    fn outlines_follow_edits_and_drags() {
        let mut editor = scene::Editor::default();
        let cube = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        editor.load(cube).unwrap();
        editor.load(cube).unwrap();
        let scene = &mut editor.scene;
        let x = |scene: &mut scene::Scene, i: usize, x: f64| {
            let mut at = scene.model.objects[i].instances[0].transform.offset();
            (at[0], at[1]) = (x, 100.);
            scene.model.objects[i].instances[0].transform.set_offset(at);
            scene.plates.reload_all_objects(&scene.model).unwrap();
        };
        x(scene, 0, 80.);
        x(scene, 1, 110.);
        let checked = |scene: &scene::Scene| {
            let print = plate_print(scene)?;
            let report = print.validate();
            report.error.map(|_| Settled {
                scale: print.settings.scale,
                outlines: report.collisions,
                heights: report.heights,
            })
        };
        let settled = checked(scene);
        assert!(!update(scene, 1, false, settled.as_ref()), "nothing is drawn while layers print together");
        scene.config.set("print_sequence", orca_config::Value::Enum(PrintSequence::ByObject as i32)).unwrap();
        let settled = checked(scene);
        assert!(update(scene, 2, false, settled.as_ref()));
        assert_eq!((scene.clearance.outlines.len(), scene.clearance.fill), (2, true));
        let mut data = vec![];
        draw(scene, &mut data);
        assert!(!data.is_empty());
        x(scene, 1, 200.);
        let settled = checked(scene);
        assert!(update(scene, 3, false, settled.as_ref()), "apart they leave the view");
        assert!(scene.clearance.outlines.is_empty());
        assert!(update(scene, 4, true, None));
        assert_eq!((scene.clearance.outlines.len(), scene.clearance.fill), (2, false));
        let before = scene.clearance.outlines[1].points[0];
        x(scene, 1, 190.);
        update(scene, 5, true, None);
        let moved = scene.clearance.outlines[1].points[0];
        let s = scene.clearance.scale.unwrap();
        assert!((s.unscaled(moved.x - before.x) + 10.).abs() < 1e-3);
    }
}
