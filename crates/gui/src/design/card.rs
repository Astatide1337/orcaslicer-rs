//! The card of a feature that is being made or changed: DesignPanel::open_tool and build_candidate.
use super::*;
use orca_cad::{BooleanMode, ExtrudeEnd, FaceGroup};

pub(super) struct Card {
    pub feature: Feature,
    /// The feature that is changed, and not a new one.
    pub edit: Option<usize>,
}

fn title(kind: Kind) -> &'static str {
    match kind {
        Kind::Sketch => "Sketch",
        Kind::Extrude => "Extrude",
        Kind::Revolve => "Revolve",
        Kind::Fillet => "Fillet",
        Kind::Chamfer => "Chamfer",
        Kind::Hole => "Hole",
        Kind::Pattern => "Pattern",
        Kind::Mirror => "Mirror",
        Kind::Transform => "Move",
        Kind::Boolean => "Boolean",
        Kind::Cut => "Cut",
        _ => "Feature",
    }
}

pub(super) fn icon_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Sketch => "design_sketch",
        Kind::Extrude => "design_extrude",
        Kind::Revolve => "design_revolve",
        Kind::Fillet => "design_filletedge",
        Kind::Chamfer => "design_chamfer",
        Kind::Hole => "design_hole",
        Kind::Pattern => "design_pattern",
        Kind::Mirror => "design_mirror",
        Kind::Transform => "design_move",
        Kind::Boolean => "design_boolean",
        Kind::Cut => "design_cut",
        _ => "design_sketch",
    }
}

/// The recipe with the card's feature in its place.
pub(super) fn candidate(d: &Document, card: &Card) -> Document {
    let mut next = d.clone();
    match card.edit.filter(|&i| i < next.recipe.features.len()) {
        Some(i) => next.recipe.features[i] = card.feature.clone(),
        None => next.recipe.features.push(card.feature.clone()),
    }
    next
}

/// A number with its two steps, as the spin controls of the cards.
fn spin(ui: &mut Ui, value: &mut f64, range: std::ops::RangeInclusive<f64>) -> bool {
    let mut changed = false;
    ui.spacing_mut().interact_size = vec2(252., 35.);
    changed |= ui
        .add(DragValue::new(value).range(range.clone()).fixed_decimals(2).speed(0.1).update_while_editing(false))
        .changed();
    for (text, step) in [("−", -1.), ("+", 1.)] {
        if ui.add_sized([36., 35.], Button::new(text)).clicked() {
            *value = (*value + step).clamp(*range.start(), *range.end());
            changed = true;
        }
    }
    changed
}

impl App {
    pub(super) fn open_card(&mut self, d: &Document, bodies: &Result<Vec<Body>, &'static str>, kind: Kind) {
        if self.design.draft.is_some() || self.design.card.is_some() {
            let text = self.tr("Finish or cancel what is open first");
            return self.design.say(text);
        }
        let count = bodies.as_ref().map_or(0, Vec::len);
        let mut f = Feature {
            kind,
            name: format!("{} {}", self.cat.context("Design", title(kind)), d.recipe.features.len() + 1),
            ..Default::default()
        };
        let picked = self.design.solid.clone();
        if kind == Kind::Extrude
            && let pick::Solid::Face(body, face) = picked
        {
            // Push/pull: the face is the profile, and it grows its own body.
            f.extrude_src_face = face as i32;
            f.target_body = body as i32;
            f.mode = BooleanMode::Add;
        } else if matches!(kind, Kind::Extrude | Kind::Revolve) {
            let sketch = self
                .design
                .row
                .filter(|&i| d.recipe.features.get(i).is_some_and(|f| f.kind == Kind::Sketch))
                .or_else(|| d.recipe.features.iter().rposition(|f| f.kind == Kind::Sketch));
            let Some(sketch) = sketch else {
                let text = self.tr(if kind == Kind::Extrude {
                    "Create a sketch, or pick a solid face, first"
                } else {
                    "Create a sketch profile to revolve first"
                });
                return self.design.fail(text);
            };
            f.sketch_ref = sketch as i32;
            f.distance2 = 5.;
        } else if kind == Kind::Boolean {
            if count < 2 {
                let text = self.tr("Boolean needs two bodies — add or import a second one");
                return self.design.fail(text);
            }
            let target = self.design.body_row.filter(|&i| i < count).unwrap_or(0);
            f.target_body = target as i32;
            f.bool_tool_body = i32::from(target == 0);
            f.mode = BooleanMode::Add;
        } else {
            if count == 0 {
                let text = self.tr("Thicken needs a solid body — add or import one first");
                return self.design.fail(text);
            }
            f.target_body = self.design.body_row.filter(|&i| i < count).unwrap_or(count - 1) as i32;
            f.dressup_size = 2.;
            f.mirror_keep_original = true;
            // Both pieces stay; one can be deleted afterwards.
            f.cut_keep_lower = kind == Kind::Cut;
            if kind == Kind::Cut
                && let Ok(bodies) = bodies
                && let Some(body) = bodies.get(f.target_body as usize)
            {
                // The plane starts through the middle, so that there are two pieces to see.
                let z = body.vertices.iter().map(|p| p[2]);
                let (low, high) = z.fold((f64::MAX, f64::MIN), |(low, high), z| (low.min(z), high.max(z)));
                f.cut_offset = (low + high) / 2.;
            }
            if let pick::Solid::Edge(_, set) = &picked
                && matches!(kind, Kind::Fillet | Kind::Chamfer)
            {
                f.dressup_edges = set.iter().map(|&n| n as i32).collect();
                f.dressup_edge = set.last().map_or(-1, |&n| n as i32);
            }
        }
        self.design.card = Some(Card { feature: f, edit: None });
        self.design.view.stamp += 1;
    }

    /// The bodies with the card's feature, while it can be built.
    pub(super) fn card_preview(&mut self, d: &Document) -> Option<Vec<Body>> {
        let card = self.design.card.as_ref()?;
        match candidate(d, card).recompute() {
            Ok(bodies) => Some(bodies),
            Err(e) => {
                let text = self.tr(e);
                self.design.fail(text);
                None
            }
        }
    }

    pub(super) fn confirm_card(&mut self, d: &Document) -> Result<(), String> {
        let Some(card) = &self.design.card else { return Ok(()) };
        let next = candidate(d, card);
        self.editor.commit_design(&next)?;
        self.design.card = None;
        self.design.row = None;
        self.design.view.stamp += 1;
        let triangles: usize = next.recompute()?.iter().map(|b| b.triangles.len()).sum();
        let text = self
            .cat
            .plural("OK — %zu triangle", "OK — %zu triangles", triangles as u32)
            .replace("%zu", &triangles.to_string());
        self.design.say(format!("✓ {text}"));
        Ok(())
    }

    /// The fields of the card, inside its frame.
    pub(super) fn card_rows(&mut self, ui: &mut Ui, d: &Document) {
        let Some(mut card) = self.design.card.take() else { return };
        // The bodies that the card's step starts from.
        let mut before = d.clone();
        before.recipe.features.truncate(card.edit.unwrap_or(before.recipe.features.len()));
        let count = if matches!(card.feature.kind, Kind::Boolean | Kind::Cut) {
            before.recompute().map_or(0, |b| b.len())
        } else {
            0
        };
        let editing = card.edit.is_some();
        let f = &mut card.feature;
        let mut changed = false;
        if f.kind == Kind::Extrude && f.extrude_src_face >= 0 {
            ui.label(self.tr("Face %d (push/pull)").replace("%d", &f.extrude_src_face.to_string()));
            ui.add_space(14.);
        } else if matches!(f.kind, Kind::Extrude | Kind::Revolve) {
            let name = d.recipe.features.get(f.sketch_ref as usize).map_or("—", |s| s.name.as_str());
            ui.label(self.tr("Sketch: ") + name);
            ui.add_space(14.);
        }
        Grid::new("design_card").num_columns(2).spacing([8., 9.]).min_col_width(93.).show(ui, |ui| {
            let number = |app: &Self, ui: &mut Ui, label: &str, value: &mut f64, range| {
                ui.label(app.tr(label));
                let c = ui.horizontal(|ui| spin(ui, value, range)).inner;
                ui.end_row();
                c
            };
            let pick = |app: &Self, ui: &mut Ui, label: &str, names: &[String], now: &mut usize| {
                ui.label(app.tr(label));
                let c = crate::controls::ComboBox::from_id_salt(label)
                    .width(320.)
                    .show_index(ui, now, names.len(), |i| names[i].clone())
                    .changed();
                ui.end_row();
                c
            };
            let results = [
                self.tr("New body"),
                self.cat.context("Boolean Mode", "Join").to_owned(),
                self.cat.context("Boolean Mode", "Cut").to_owned(),
                self.tr("Intersect"),
            ];
            let tick = |app: &Self, ui: &mut Ui, label: &str, on: &mut bool| {
                ui.label(app.tr(label));
                let c = crate::controls::Checkbox::without_text(on);
                let c = ui.add(c).changed();
                ui.end_row();
                c
            };
            let axes = [self.tr("Plane X"), self.tr("Plane Y")];
            match f.kind {
                Kind::Extrude => {
                    changed |= number(self, ui, "Extrude dist", &mut f.distance, -1000.0..=1000.);
                    let ends = ["Blind", "Symmetric", "Two-sided", "Through all", "Up to face", "Up to vertex"]
                        .map(|s| self.tr(s));
                    let mut end = f.extrude_end as usize;
                    if pick(self, ui, "End", &ends, &mut end) {
                        f.extrude_end = [
                            ExtrudeEnd::Blind,
                            ExtrudeEnd::Symmetric,
                            ExtrudeEnd::TwoSided,
                            ExtrudeEnd::ThroughAll,
                            ExtrudeEnd::UpToFace,
                            ExtrudeEnd::UpToVertex,
                        ][end];
                        changed = true;
                    }
                    changed |= number(self, ui, "2nd dist", &mut f.distance2, 0.0..=100000.);
                    changed |= number(self, ui, "Taper (°)", &mut f.taper_deg, -89.0..=89.);
                }
                Kind::Revolve => {
                    changed |= number(self, ui, "Angle (°)", &mut f.revolve_angle, 1.0..=360.);
                    let mut axis = f.revolve_axis.clamp(0, 1) as usize;
                    if pick(self, ui, "Axis", &axes, &mut axis) {
                        f.revolve_axis = axis as i32;
                        changed = true;
                    }
                }
                Kind::Fillet | Kind::Chamfer => {
                    let types = [self.tr("Fillet"), self.tr("Chamfer")];
                    let mut kind = usize::from(f.kind == Kind::Chamfer);
                    if pick(self, ui, "Type", &types, &mut kind) {
                        f.kind = if kind == 1 { Kind::Chamfer } else { Kind::Fillet };
                        changed = true;
                    }
                    let edges = f.dressup_edges.len();
                    ui.label(self.tr("Edge"));
                    ui.label(match edges {
                        0 => self.tr("(no edge picked — group below)"),
                        1 => self.tr("Edge %d").replace("%d", &f.dressup_edge.to_string()),
                        n => self.cat.plural("%zu edge", "%zu edges", n as u32).replace("%zu", &n.to_string()),
                    });
                    ui.end_row();
                    let groups = ["Top", "Bottom", "Lateral", "All"].map(|s| self.tr(s));
                    let mut group = f.face_group as usize;
                    ui.label(self.tr("Edges"));
                    let combo = crate::controls::ComboBox::from_id_salt("Edges").width(320.);
                    let chosen = ui.add_enabled_ui(edges == 0, |ui| {
                        combo.show_index(ui, &mut group, groups.len(), |i| groups[i].clone()).changed()
                    });
                    ui.end_row();
                    if chosen.inner {
                        f.face_group = [FaceGroup::Top, FaceGroup::Bottom, FaceGroup::Lateral, FaceGroup::All][group];
                        changed = true;
                    }
                    changed |= number(self, ui, "Size (r/dist)", &mut f.dressup_size, 0.1..=1000.);
                }
                Kind::Cut => {
                    let names: Vec<String> =
                        (1..=count).map(|n| self.tr("Body %zu").replace("%zu", &n.to_string())).collect();
                    let mut body = usize::try_from(f.target_body).unwrap_or(0);
                    if pick(self, ui, "Body", &names, &mut body) {
                        f.target_body = body as i32;
                        changed = true;
                    }
                    let planes = planes::NAMES.map(str::to_owned);
                    let mut base = f.plane_base.clamp(0, 2) as usize;
                    if pick(self, ui, "Plane", &planes, &mut base) {
                        f.plane_base = base as i32;
                        f.plane = planes::plane(base);
                        changed = true;
                    }
                    changed |= number(self, ui, "Offset", &mut f.cut_offset, -10000.0..=10000.);
                }
                Kind::Boolean => {
                    let operations = [
                        self.cat.context("Boolean Mode", "Join").to_owned(),
                        self.tr("Subtract"),
                        self.tr("Intersect"),
                    ];
                    let modes = [BooleanMode::Add, BooleanMode::Cut, BooleanMode::Intersect];
                    let mut operation = modes.iter().position(|&m| m == f.mode).unwrap_or(0);
                    if pick(self, ui, "Operation", &operations, &mut operation) {
                        f.mode = modes[operation];
                        changed = true;
                    }
                    let names: Vec<String> =
                        (1..=count).map(|n| self.tr("Body %zu").replace("%zu", &n.to_string())).collect();
                    for (label, body) in [("Target (kept)", &mut f.target_body), ("Tool", &mut f.bool_tool_body)] {
                        let mut now = usize::try_from(*body).unwrap_or(0);
                        if pick(self, ui, label, &names, &mut now) {
                            *body = now as i32;
                            changed = true;
                        }
                    }
                    changed |= tick(self, ui, "Keep tool body", &mut f.bool_keep_tool);
                }
                Kind::Hole => {
                    changed |= number(self, ui, "Diameter", &mut f.hole_diameter, 0.1..=1000.);
                    changed |= number(self, ui, "Depth", &mut f.hole_depth, 0.1..=1000.);
                    changed |= tick(self, ui, "Through all", &mut f.hole_through);
                    changed |= number(self, ui, "Pos X", &mut f.hole_x, -1000.0..=1000.);
                    changed |= number(self, ui, "Pos Y", &mut f.hole_y, -1000.0..=1000.);
                }
                Kind::Pattern => {
                    let types = ["Linear", "Circular"].map(|s| self.cat.context("Design", s).to_owned());
                    let mut circular = usize::from(f.pattern_circular);
                    if pick(self, ui, "Type", &types, &mut circular) {
                        f.pattern_circular = circular == 1;
                        changed = true;
                    }
                    let mut count = f64::from(f.pattern_count);
                    changed |= number(self, ui, "Count", &mut count, 1.0..=999.);
                    f.pattern_count = count.round() as i32;
                    if f.pattern_circular {
                        changed |= number(self, ui, "Total angle (°)", &mut f.pattern_angle, 1.0..=360.);
                    } else {
                        changed |= number(self, ui, "Spacing", &mut f.pattern_spacing, 0.01..=100000.);
                        let mut dir = f.pattern_dir.clamp(0, 1) as usize;
                        if pick(self, ui, "Direction", &axes, &mut dir) {
                            f.pattern_dir = dir as i32;
                            changed = true;
                        }
                    }
                }
                Kind::Mirror => {
                    let planes = planes::NAMES.map(str::to_owned);
                    let mut base = f.plane_base.clamp(0, 2) as usize;
                    if pick(self, ui, "Plane", &planes, &mut base) {
                        f.plane_base = base as i32;
                        f.plane = planes::plane(base);
                        f.plane.origin = self.design_origin(d);
                        changed = true;
                    }
                    changed |= tick(self, ui, "Keep original", &mut f.mirror_keep_original);
                }
                Kind::Transform => {
                    for (k, label) in ["Translate X", "Translate Y", "Translate Z"].into_iter().enumerate() {
                        changed |= number(self, ui, label, &mut f.xf_translate[k], -100000.0..=100000.);
                    }
                    changed |= number(self, ui, "Angle (°)", &mut f.xf_angle_deg, -360.0..=360.);
                    changed |= tick(self, ui, "Copy", &mut f.xf_copy);
                }
                _ => {}
            }
            if matches!(f.kind, Kind::Extrude | Kind::Revolve) {
                let mut mode = f.mode as usize;
                if pick(self, ui, "Result", &results, &mut mode) {
                    f.mode = [BooleanMode::New, BooleanMode::Add, BooleanMode::Cut, BooleanMode::Intersect][mode];
                    changed = true;
                }
                changed |= tick(self, ui, "Flip direction", &mut f.flip);
            }
        });
        if editing {
            changed |= self.expression_rows(ui, d, &mut card);
        }
        if changed {
            self.design.view.stamp += 1;
            self.design.failed = false;
        }
        self.design.card = Some(card);
    }
}

/// The values of a feature that an expression can drive.
fn expression_fields(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Extrude => &["distance", "distance2", "taper_deg"],
        Kind::Revolve => &["revolve_angle"],
        Kind::Fillet | Kind::Chamfer => &["dressup_size"],
        Kind::Hole => &["hole_diameter", "hole_depth", "hole_x", "hole_y"],
        Kind::Pattern => &["pattern_count", "pattern_spacing", "pattern_angle"],
        _ => &[],
    }
}

impl App {
    /// Binds a value of the feature being edited to an expression; true when that changed it.
    fn expression_rows(&mut self, ui: &mut Ui, d: &Document, card: &mut Card) -> bool {
        let fields = expression_fields(card.feature.kind);
        if fields.is_empty() {
            return false;
        }
        ui.add_space(14.);
        ui.label(self.tr("Expression"));
        ui.separator();
        let mut field = self.design.expression.0.min(fields.len() - 1);
        let mut text = std::mem::take(&mut self.design.expression.1);
        let (mut set, mut clear) = (false, false);
        Grid::new("design_expression").num_columns(2).spacing([8., 9.]).min_col_width(93.).show(ui, |ui| {
            ui.label(self.tr("Field"));
            crate::controls::ComboBox::from_id_salt("expression_field").width(320.).show_index(
                ui,
                &mut field,
                fields.len(),
                |i| fields[i],
            );
            ui.end_row();
            ui.label(self.tr("Expression"));
            crate::controls::field(ui, &mut text, 220.);
            ui.end_row();
        });
        ui.horizontal(|ui| {
            set = ui.button(self.tr("Set")).clicked();
            clear = ui.button(self.tr("Clear")).clicked();
        });
        let before = card.feature.expr.clone();
        if set && !text.trim().is_empty() {
            card.feature.expr.insert(fields[field].into(), text.trim().into());
        }
        if clear && card.feature.expr.remove(fields[field]).is_none() {
            let text = self.tr("No binding for that field");
            self.design.fail(text);
        }
        let mut changed = card.feature.expr != before;
        // A binding that does not evaluate is not kept.
        if changed && let Err(e) = candidate(d, card).recompute() {
            let text = self.tr(e);
            self.design.fail(text);
            card.feature.expr = before;
            changed = false;
        } else if changed && set {
            text.clear();
        }
        let bound: Vec<String> = card.feature.expr.iter().map(|(f, e)| format!("{f} = {e}")).collect();
        ui.label(if bound.is_empty() { self.tr("(no bindings)") } else { bound.join("; ") });
        self.design.expression = (field, text);
        changed
    }
}

#[test]
fn every_field_offered_for_an_expression_can_be_driven() {
    for kind in [Kind::Extrude, Kind::Revolve, Kind::Fillet, Kind::Chamfer, Kind::Hole, Kind::Pattern] {
        for &field in expression_fields(kind) {
            let mut d = Document::default();
            let mut f = Feature { kind, ..Default::default() };
            f.expr.insert(field.into(), "2+1".into());
            d.recipe.features.push(f);
            assert!(d.recipe.evaluated().is_ok(), "{field}");
        }
    }
}
