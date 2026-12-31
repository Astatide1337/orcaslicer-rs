//! Planar sketch interaction. Persistent geometry always belongs to the recipe.
use super::*;
use glam::{DVec2 as V, DVec3 as W};
use orca_cad::{
    SketchConstraintType as Constraint, SketchEntityConstraintDef as Relation, SketchPointRole, import, inference,
};
use std::f64::consts::{PI, TAU};
#[derive(Default)]
pub(super) struct Tools {
    pub construction: bool,
    pub base: usize,
    pub fit: bool,
    pub pan: Vec2,
    pub selection: Selection,
    pub inline: String,
    text: Option<String>,
    height: Option<f32>,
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
    fn remove(&mut self, f: &mut Feature, i: usize) {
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
    fn pick(&mut self, f: &Feature, at: [f64; 2], unit: f64) -> Option<usize> {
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
fn badges(f: &Feature, unit: f64) -> impl Iterator<Item = (usize, V)> + '_ {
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
fn parse(text: &str) -> Option<f64> {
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
pub(super) fn fit(d: &Document, index: Option<usize>, draft: Option<&Feature>, rect: Rect) -> Option<(f32, Vec2)> {
    let [a, b] = if let Some(f) = index.and_then(|i| d.recipe.features.get(i)) {
        let local = Feature { plane: Default::default(), ..f.clone() };
        bounds([&local].into_iter(), true)?
    } else {
        bounds(
            d.recipe
                .features
                .iter()
                .enumerate()
                .filter_map(|(i, f)| index.is_none_or(|j| i == j).then_some(f))
                .chain(draft),
            true,
        )?
    };
    let scale = (0.85 * (rect.width() / (b.x - a.x) as f32).min(rect.height() / (b.y - a.y) as f32)).clamp(0.01, 40.);
    Some((scale, vec2(-(a.x + b.x) as f32, (a.y + b.y) as f32) * 0.5 * scale))
}
pub(super) fn extra(mode: usize, a: [f64; 2], b: [f64; 2]) -> Option<Feature> {
    let mut f = Feature { name: "Sketch".into(), ..Default::default() };
    let delta = V::from(b) - V::from(a);
    let r = delta.length();
    if r == 0. {
        return None;
    }
    match mode {
        3 => {
            let t = delta.to_angle();
            f.entities.push(SketchEntity {
                kind: EntityType::Arc,
                center: a,
                radius: r,
                p0: b,
                p1: (V::from(a) + delta.perp()).to_array(),
                start_angle: t,
                end_angle: t + PI / 2.,
                ..Default::default()
            })
        }
        4 => {
            if delta.x == 0. || delta.y == 0. {
                return None;
            }
            f.entities.push(SketchEntity {
                kind: EntityType::Ellipse,
                center: a,
                radius: delta.x.abs(),
                rminor: delta.y.abs(),
                ..Default::default()
            });
        }
        5 => {
            f.profile.closed = true;
            f.profile.points =
                (0..6).map(|i| (V::from(a) + V::from_angle(i as f64 * PI / 3.).rotate(delta)).to_array()).collect();
        }
        6 => {
            if delta.y == 0. || delta.x == 0. {
                return None;
            }
            let radius = delta.y.abs();
            let mut c = [a[0], b[0]];
            c.sort_by(f64::total_cmp);
            for (x, u, sign) in [(c[0], c[1], 1.), (c[1], c[0], -1.)] {
                let p = [u, a[1] + sign * radius];
                f.entities.push(SketchEntity { p0: [x, p[1]], p1: p, ..Default::default() });
                f.entities.push(SketchEntity {
                    kind: EntityType::Arc,
                    p0: p,
                    p1: [u, a[1] - sign * radius],
                    center: [u, a[1]],
                    radius,
                    start_angle: sign * PI / 2.,
                    end_angle: sign * PI / 2. - PI,
                    ..Default::default()
                });
            }
        }
        _ => return None,
    }
    Some(f)
}
impl Design {
    pub(super) fn tool(&mut self, mode: usize) {
        if self.mode != mode {
            self.tools.selection.clear();
            self.start = None;
            self.mode = mode;
        }
    }
    pub(super) fn history(&mut self, editor: &mut Editor, id: &str) -> Result<(), String> {
        editor.command(id)?;
        self.tools.selection.clear();
        self.start = None;
        Ok(())
    }
}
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
impl Tools {
    pub fn constrain(&mut self, f: &mut Feature, kind: Constraint) -> Result<(), String> {
        let Selection::Entity(i) = self.selection else { return Err("Pick a line first".into()) };
        if !f.entities.get(i).is_some_and(|e| e.kind == EntityType::Line) {
            return Err("Pick a line first".into());
        }
        let value = if kind == Constraint::Distance {
            parse(&self.inline).filter(|v| *v > 0.).ok_or("Enter a positive length")?
        } else {
            0.
        };
        f.entity_constraints.push(Relation {
            kind,
            ea: i as i32,
            eb: i as i32,
            rb: SketchPointRole::P1,
            value,
            ..Default::default()
        });
        f.solve_sketch()?;
        self.selection = Selection::Badge(f.entity_constraints.len() - 1);
        Ok(())
    }
    pub fn interact(
        &mut self,
        ui: &Ui,
        response: &Response,
        p: &Painter,
        f: &mut Feature,
        origin: Pos2,
        scale: f32,
    ) -> bool {
        let unit = 1. / scale as f64;
        if response.clicked()
            && let Some(pt) = response.interact_pointer_pos()
        {
            let v = (pt - origin) / scale;
            self.selection.pick(f, [v.x as f64, -v.y as f64], unit);
        }
        let pos = |v: V| origin + vec2(v.x as f32, -v.y as f32) * scale;
        if let Selection::Entity(i) = self.selection
            && let Some(e) = f.entities.get(i)
            && e.kind == EntityType::Line
        {
            p.line_segment([pos(e.p0.into()), pos(e.p1.into())], Stroke::new(3., Color32::ORANGE));
        }
        for (i, v) in badges(f, unit) {
            let center = pos(v);
            p.circle_filled(
                center,
                7.,
                if self.selection == Selection::Badge(i) { Color32::ORANGE } else { Color32::DARK_GRAY },
            );
            let glyph = match f.entity_constraints[i].kind {
                Constraint::Horizontal => "H",
                Constraint::Vertical => "V",
                Constraint::Distance => "↔",
                Constraint::Perpendicular => "⊥",
                Constraint::Parallel => "∥",
                _ => "•",
            };
            p.text(center, Align2::CENTER_CENTER, glyph, FontId::proportional(11.), Color32::WHITE);
        }
        if !ui.ctx().wants_keyboard_input()
            && ui.input(|i| i.key_pressed(Key::Delete))
            && let Selection::Badge(i) = self.selection
        {
            self.selection.remove(f, i);
            return true;
        }
        false
    }
}
impl App {
    pub(super) fn sketch_bar(&mut self, ui: &mut Ui, d: &mut Document, index: Option<usize>) -> Result<bool, String> {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| -> Result<(), String> {
            planes::choose(ui, &mut self.design.tools.base);
            for (i, name) in ["Arc", "Ellipse", "Polygon", "Slot"].into_iter().enumerate() {
                let label = self.tr(name);
                if ui.selectable_label(self.design.mode == i + 3, label).clicked() {
                    self.design.tool(i + 3);
                }
            }
            let label = self.tr("Construction");
            crate::controls::tick(ui, &mut self.design.tools.construction, label);
            if ui.button(self.tr("Fit")).clicked() {
                self.design.tools.fit = true
            }
            if ui.button(self.tr("Text")).clicked() {
                self.design.tools.text = Some(String::new())
            }
            if ui.button(self.tr("SVG")).clicked()
                && let Some(path) = dialog::pick("*.svg")?
            {
                let data = std::fs::read(path).map_err(|e| e.to_string())?;
                let imported_regions = import::svg(&data, 1.)?;
                self.design.tools.selection.clear();
                self.design.selected = Some(d.recipe.features.len());
                d.recipe.features.push(Feature {
                    name: "SVG".into(),
                    plane: planes::plane(self.design.tools.base),
                    imported_regions,
                    ..Default::default()
                });
                self.design.tools.fit = true;
                changed = true;
            }
            if let Some(f) = index.and_then(|i| d.recipe.features.get_mut(i)) {
                if f.profile.closed
                    && f.profile.points.len() >= 3
                    && f.entities.is_empty()
                    && f.constraints.is_empty()
                    && ui.button(self.tr("Constrain")).clicked()
                {
                    constrain_loop(f);
                    self.design.tools.selection.clear();
                    changed = true;
                }
                if matches!(self.design.tools.selection, Selection::Entity(_)) {
                    for (kind, name) in [(Constraint::Horizontal, "Horizontal"), (Constraint::Vertical, "Vertical")] {
                        if ui.button(self.tr(name)).clicked() {
                            self.design.tools.constrain(f, kind)?;
                            changed = true;
                        }
                    }
                    let response = ui.add(TextEdit::singleline(&mut self.design.tools.inline).desired_width(70.));
                    if ui.button(self.tr("Length")).clicked()
                        || (response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                    {
                        self.design.tools.constrain(f, Constraint::Distance)?;
                        changed = true;
                    }
                } else if let Selection::Badge(i) = self.design.tools.selection
                    && ui.button(self.tr("Delete constraint")).clicked()
                {
                    self.design.tools.selection.remove(f, i);
                    changed = true;
                }
            }
            Ok(())
        })
        .inner?;
        if let Some(mut content) = self.design.tools.text.take() {
            let mut open = true;
            let mut apply = false;
            Window::new(self.tr("Sketch text")).open(&mut open).collapsible(false).show(ui.ctx(), |ui| {
                ui.text_edit_singleline(&mut content);
                ui.label(self.tr("Height"));
                ui.add(DragValue::new(self.design.tools.height.get_or_insert(10.)).range(0.1..=500.).suffix(" mm"));
                apply = ui.add_enabled(!content.trim().is_empty(), Button::new(self.tr("OK"))).clicked();
            });
            if apply {
                let name = "HarmonyOS_Sans_SC_Regular.ttf";
                let bytes = std::fs::read(self.root.join("fonts").join(name)).map_err(|e| e.to_string())?;
                let height = self.design.tools.height.unwrap_or(10.);
                let imported_regions = import::text(&bytes, &content, height)?;
                self.design.tools.selection.clear();
                self.design.selected = Some(d.recipe.features.len());
                d.recipe.features.push(Feature {
                    name: "Text".into(),
                    text_string: content,
                    plane: planes::plane(self.design.tools.base),
                    text_height: height as f64,
                    text_font: name.into(),
                    imported_regions,
                    ..Default::default()
                });
                self.design.tools.fit = true;
                changed = true;
            } else if open {
                self.design.tools.text = Some(content)
            }
        }
        Ok(changed)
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
                            design.history(&mut editor, "undo").unwrap();
                            assert_eq!(design.tools.selection, Selection::None);
                            assert!(editor.design_doc().unwrap().recipe.features.is_empty());
                        }
                        29 => {
                            design.tool(2);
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
