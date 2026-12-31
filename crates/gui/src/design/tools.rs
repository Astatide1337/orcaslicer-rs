//! Planar sketch interaction. Persistent geometry always belongs to the recipe.
use super::*;
use glam::DVec2 as V;
#[cfg(test)]
use glam::DVec3 as W;
#[cfg(test)]
use orca_cad::SketchConstraintType as Constraint;
#[cfg(test)]
use orca_cad::import;
use orca_cad::inference;
#[cfg(test)]
use std::f64::consts::PI;
use std::f64::consts::TAU;
#[derive(Default)]
pub(super) struct Tools {
    pub selection: Selection,
}
#[derive(Default, Debug, PartialEq)]
pub(super) enum Selection {
    #[default]
    None,
    Entity(usize),
    Badge(usize),
}
impl Selection {
    pub fn clear(&mut self) {
        *self = Self::None;
    }
    pub(super) fn remove(&mut self, f: &mut Feature, i: usize) {
        if i >= f.entity_constraints.len() {
            return;
        }
        f.entity_constraints.remove(i);
        if let Self::Badge(j) = self {
            if *j == i {
                *self = Self::None
            } else if *j > i {
                *j -= 1
            }
        }
    }
    pub(super) fn pick(&mut self, f: &Feature, at: [f64; 2], unit: f64) -> Option<usize> {
        let query = V::from(at);
        if let Some((i, _)) = badges(f, unit)
            .filter_map(|(i, p)| {
                let d = query.distance(p);
                (d < 0.6 * (11. * unit).max(1e-4)).then_some((i, d))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            *self = Self::Badge(i);
            return Some(i);
        }
        *self =
            inference::snap(&f.entities, at, 6. * unit, false).and_then(|s| s.entity).map_or(Self::None, Self::Entity);
        None
    }
}
pub(super) fn badges(f: &Feature, unit: f64) -> impl Iterator<Item = (usize, V)> + '_ {
    let mut stacked = vec![0; f.entities.len()];
    f.entity_constraints.iter().enumerate().filter_map(move |(i, k)| {
        let index = k.ea as usize;
        let e = f.entities.get(index)?;
        let a = match e.kind {
            EntityType::Point => V::from(e.p0),
            EntityType::Line | EntityType::BSpline => (V::from(e.p0) + V::from(e.p1)) * 0.5,
            _ => V::from(e.center),
        };
        stacked[index] += 1;
        Some((i, a + V::Y * (1.5 * (11. * unit).max(1e-4) * stacked[index] as f64)))
    })
}
pub(super) fn parse(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite())
}
pub(super) fn curve(e: &SketchEntity) -> Vec<[f64; 2]> {
    let (a, b) = if e.kind == EntityType::Ellipse { (0., TAU) } else { (e.start_angle, e.end_angle) };
    let minor = if e.kind == EntityType::Arc { e.radius } else { e.rminor };
    (0..=128)
        .map(|i| {
            let t = a + (b - a) * i as f64 / 128.;
            (V::from(e.center) + V::from_angle(e.rotation).rotate(V::new(e.radius * t.cos(), minor * t.sin())))
                .to_array()
        })
        .collect()
}
#[cfg(test)]
fn points(f: &Feature) -> Vec<[f64; 2]> {
    if !f.imported_regions.is_empty() {
        return import::transform(&f.imported_regions, f.import_offset, [f.import_scale_x, f.import_scale_y])
            .into_iter()
            .flatten()
            .flatten()
            .collect();
    }
    if !f.profile.points.is_empty() {
        return f.profile.points.clone();
    }
    let mut result = vec![];
    for e in &f.entities {
        match e.kind {
            EntityType::Circle => {
                for k in [-1., 1.] {
                    for v in [V::X, V::Y] {
                        result.push((V::from(e.center) + v * e.radius * k).to_array())
                    }
                }
            }
            EntityType::Point => result.push(e.p0),
            EntityType::Line => result.extend([e.p0, e.p1]),
            EntityType::BSpline => result.extend(e.ctrl.iter().copied()),
            _ => result.extend(curve(e)),
        }
    }
    if f.entities.is_empty() {
        let (x, y) = if f.shape == SketchShape::Circle { (f.radius, f.radius) } else { (f.width / 2., f.height / 2.) };
        result.extend([[-x, -y], [x, y]]);
    }
    result
}
#[cfg(test)]
fn bounds<'a>(features: impl Iterator<Item = &'a Feature>, pad: bool) -> Option<[W; 2]> {
    let (mut lo, mut hi) = (W::splat(f64::INFINITY), W::splat(f64::NEG_INFINITY));
    for f in features.filter(|f| f.kind == Kind::Sketch && f.enabled) {
        for [x, y] in points(f) {
            let p = W::from(f.plane.origin) + W::from(f.plane.x_axis) * x + W::from(f.plane.y_axis) * y;
            lo = lo.min(p);
            hi = hi.max(p)
        }
    }
    if !lo.is_finite() {
        return None;
    }
    let grow = if pad { (W::splat(10.) - (hi - lo)).max(W::ZERO) * 0.5 } else { W::ZERO };
    Some([lo - grow, hi + grow])
}
impl Design {
    /// `DesignSketchTool::set_tool`: what the old tool shows is applied first.
    pub(super) fn tool(&mut self, mode: session::Mode) -> Result<(), &'static str> {
        let typed = self.session.entry.as_ref().map(|e| &e.target);
        let mut result = Ok(());
        if matches!(typed, Some(session::Target::Op | session::Target::Count)) {
            result = self.accept_entry();
        }
        if self.session.op.ready(self.session.mode) {
            result = result.and(self.confirm_op());
        }
        self.drop_op();
        if self.session.mode != mode {
            self.tools.selection.clear();
            self.session.points.clear();
            self.session.mode = mode;
        }
        result
    }
}
#[cfg(test)]
use orca_cad::{SketchEntityConstraintDef as Relation, SketchPointRole};
#[cfg(test)]
fn constrain_loop(f: &mut Feature) {
    let points = std::mem::take(&mut f.profile.points);
    f.profile.closed = false;
    for (i, &a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        f.entities.push(SketchEntity { p0: a, p1: b, ..Default::default() });
        f.entity_constraints.push(Relation {
            kind: Constraint::Coincident,
            ea: i as i32,
            ra: SketchPointRole::P1,
            eb: ((i + 1) % points.len()) as i32,
            ..Default::default()
        });
        if a[0] == b[0] || a[1] == b[1] {
            f.entity_constraints.push(Relation {
                kind: if a[0] == b[0] { Constraint::Vertical } else { Constraint::Horizontal },
                ea: i as i32,
                eb: i as i32,
                rb: SketchPointRole::P1,
                ..Default::default()
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_sketch_tool_cases() {
        let mut passed = 0;
        for line in include_str!("sketch.tsv").lines() {
            let (n, name) = line.split_once('\t').unwrap();
            let id = n.parse::<usize>().unwrap();
            let c = |x, y, r| sketch(1, [x, y], [x + r, y]).unwrap();
            let first = c(50., 20., 10.);
            let second = c(-60., 0., 5.);
            let mut line = sketch(2, [0., 0.], [0., 100.]).unwrap();
            line.plane = planes::plane(1);
            match id {
                1 => {
                    let [a, b] = bounds([&first].into_iter(), false).unwrap();
                    assert_eq!(a.to_array(), [40., 10., 0.]);
                    assert_eq!(b.to_array(), [60., 30., 0.]);
                }
                2 => {
                    let [a, b] = bounds([&first, &second].into_iter(), true).unwrap();
                    assert_eq!((a.x, b.x), (-65., 60.));
                }
                3 => {
                    let [a, b] = bounds([&first, &second, &line].into_iter(), true).unwrap();
                    assert_eq!((a.x, b.z), (-65., 100.));
                }
                4 => {
                    let [a, b] = bounds([&second].into_iter(), true).unwrap();
                    assert_eq!((a.z, b.z), (-5., 5.));
                }
                5 => assert!(bounds(std::iter::empty(), true).is_none()),
                6 => {
                    let mut f = c(10., 20., 5.);
                    f.plane = planes::plane(1);
                    let [a, b] = bounds([&f].into_iter(), false).unwrap();
                    assert_eq!(a.to_array(), [5., 0., 15.]);
                    assert_eq!(b.to_array(), [15., 0., 25.]);
                    f.entities = vec![SketchEntity { kind: EntityType::Point, p0: [3., 4.], ..Default::default() }];
                    let [a, b] = bounds([&f].into_iter(), false).unwrap();
                    assert_eq!(a, b);
                    assert_eq!(a.to_array(), [3., 0., 4.]);
                }
                8 => {
                    let mut f = sketch(2, [0., 0.], [100., 4.]).unwrap();
                    f.plane.origin[2] = 3.;
                    let [a, b] = bounds([&f].into_iter(), true).unwrap();
                    assert_eq!((b - a).to_array(), [100., 10., 10.]);
                    assert_eq!(a.z + b.z, 6.);
                }
                7 => arrow::check_pick(),
                9..=17 => planes::check(id),
                18 | 19 => arrow::check(id),
                20..=32 => {
                    let mut f = sketch(0, [-50., 30.], [50., -30.]).unwrap();
                    constrain_loop(&mut f);
                    assert_eq!(f.entity_constraints.len(), 8);
                    let mut design = Design::default();
                    let s = &mut design.tools.selection;
                    let unit = 0.1;
                    let (idx, point) = badges(&f, unit)
                        .find(|(i, _)| f.entity_constraints[*i].kind == Constraint::Horizontal)
                        .unwrap();
                    assert!(idx > 0);
                    let top = point.to_array();
                    assert_eq!(s.pick(&f, top, unit), Some(idx));
                    assert_eq!(*s, Selection::Badge(idx));
                    match id {
                        20 => assert_eq!(f.entity_constraints.len(), 8),
                        21 | 32 => {
                            assert_eq!(s.pick(&f, [0., 0.], unit), None);
                            assert_eq!(*s, Selection::None);
                        }
                        22 => assert_eq!(s.pick(&f, top, unit), Some(idx)),
                        23 => {
                            s.remove(&mut f, idx);
                            assert_eq!(f.entity_constraints.len(), 7);
                            assert_eq!(*s, Selection::None);
                            assert!(
                                !f.entity_constraints.iter().any(|k| k.kind == Constraint::Horizontal && k.ea == 0)
                            );
                        }
                        27 => {
                            s.remove(&mut f, 0);
                            assert_eq!(*s, Selection::Badge(idx - 1));
                            assert_eq!(f.entity_constraints[idx - 1].kind, Constraint::Horizontal);
                            assert_eq!(f.entity_constraints[idx - 1].ea, 0);
                        }
                        28 => {
                            let mut editor = Editor::default();
                            let mut d = Document::default();
                            d.recipe.features.push(f);
                            editor.commit_design(&d).unwrap();
                            *s = Selection::Badge(7);
                            assert!(
                                design
                                    .history(
                                        &mut editor,
                                        false,
                                        &Language::load(Path::new("../../resources"), "en").unwrap()
                                    )
                                    .is_some()
                            );
                            assert_eq!(design.tools.selection, Selection::None);
                            assert!(editor.design_doc().unwrap().recipe.features.is_empty());
                        }
                        29 => {
                            design.tool(session::Mode::Line).unwrap();
                            assert_eq!(design.tools.selection, Selection::None);
                        }
                        24 | 25 | 30 | 31 => {
                            s.pick(&f, [0., 30.], unit);
                            assert_eq!(*s, Selection::Entity(0));
                            if id == 25 || id == 30 {
                                s.pick(&f, top, unit);
                                assert_eq!(*s, Selection::Badge(idx));
                            }
                        }
                        26 => {
                            s.clear();
                            assert_eq!(*s, Selection::None);
                        }
                        _ => unreachable!(),
                    }
                }
                33 => {
                    for (text, n) in [("10", 10.), ("10.5", 10.5), ("10,5", 10.5), ("-2.25", -2.25), (" 3.5 ", 3.5)] {
                        assert_eq!(parse(text), Some(n))
                    }
                }
                34 => {
                    for text in ["", "abc", "12mm", "1.5.2", "NaN", "inf"] {
                        assert_eq!(parse(text), None)
                    }
                }
                _ => panic!("Missing sketch scenario {id}"),
            }
            eprintln!("{id} {name}");
            passed += 1;
        }
        assert_eq!(passed, 34);
        eprintln!("DesignSketchTool {passed}/{} scenarios", include_str!("sketch.tsv").lines().count());
    }
    #[test]
    fn slot_roundtrip() {
        let mut d = Document::default();
        d.recipe.features.push(sketch(6, [-10., 0.], [10., 5.]).unwrap());
        d.recipe.features.push(Feature { kind: Kind::Extrude, sketch_ref: 0, distance: 4., ..Default::default() });
        let back = Document::decode(&d.encode()).unwrap();
        assert!((back.recompute().unwrap()[0].volume - (200. + 25. * PI) * 4.).abs() < 1e-6)
    }
}
