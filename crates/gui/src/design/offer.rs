//! DesignOffer.hpp and DesignPanel::show_offer_menu: what the right button offers for the selection.
use super::*;
use session::Mode;

/// `OfferSel`
#[derive(Clone, Copy, PartialEq, Debug)]
enum Picked {
    Nothing = 0,
    FacePlanar = 1,
    FaceCurved = 2,
    EdgeStraight = 4,
    EdgeRound = 5,
    Vertex = 6,
    Body = 7,
    SketchProfile = 14,
    SketchNothing = 15,
    SketchLine = 16,
    SketchCurve = 17,
    SketchPoint = 18,
    TwoEntities = 19,
}

struct Verb {
    id: &'static str,
    name: &'static str,
    row: usize,
    key: &'static str,
    accepts: u32,
    bodies: usize,
    sketches: usize,
    sketching: bool,
    family: &'static str,
    refusal: &'static str,
    hint: &'static str,
}

fn verbs() -> impl Iterator<Item = Verb> {
    include_str!("offer.tsv").lines().filter_map(|line| {
        let mut f = line.split('\t');
        let mut next = || f.next();
        Some(Verb {
            id: next()?,
            name: next()?,
            row: next()?.parse().ok()?,
            key: next()?,
            accepts: next()?.parse().ok()?,
            bodies: next()?.parse().ok()?,
            sketches: next()?.parse().ok()?,
            sketching: next()? == "1",
            family: next()?,
            refusal: next()?,
            hint: next()?,
        })
    })
}

/// `kOfferRowNames`; the verbs of the last one stand at the top level.
const ROWS: [&str; 9] =
    ["Create", "Add material", "Remove", "Fillet / chamfer / draft", "Repeat", "Transform", "Reference", "Modify", ""];

/// The tool of the sketch that a verb arms.
fn mode_of(id: &str) -> Option<Mode> {
    Some(match id {
        "sk_line_t" => Mode::Line,
        "sk_polyline" => Mode::Polyline,
        "sk_rect" => Mode::Rect,
        "sk_rect_center" => Mode::CenterRect,
        "sk_circle" => Mode::Circle,
        "sk_arc_t" => Mode::Arc,
        "sk_slot" => Mode::Slot,
        "sk_ellipse" => Mode::Ellipse,
        "sk_spline" => Mode::Spline,
        "sk_polygon" => Mode::Polygon,
        "sk_point_t" => Mode::Point,
        "sk_rect_oblique" => Mode::ObliqueRect,
        "sk_rect_rounded" => Mode::RoundedRect,
        "sk_circle_2pt" => Mode::TwoPointCircle,
        "sk_circle_3pt" => Mode::ThreePointCircle,
        "sk_arc_tangent" => Mode::TangentArc,
        "sk_arc_center" => Mode::CenterArc,
        "sk_slot_arc" => Mode::ArcSlot,
        "sk_ellipse_arc" => Mode::EllipseArc,
        "sk_trim" => Mode::Trim,
        "sk_extend" => Mode::Extend,
        "sk_fillet" => Mode::Fillet,
        "sk_chamfer" => Mode::Chamfer,
        "sk_offset" => Mode::Offset,
        "sk_mirror" => Mode::Mirror,
        "sk_move" => Mode::Move,
        "sk_rotate" => Mode::Rotate,
        "sk_scale" => Mode::Scale,
        "sk_array" => Mode::Array,
        "sk_array_polar" => Mode::PolarArray,
        "sk_dimension" => Mode::Dimension,
        "sk_poly_3" | "sk_poly_4" | "sk_poly_5" | "sk_poly_8" | "sk_poly_12" => Mode::Polygon,
        _ => return None,
    })
}

/// The feature that a verb of the model opens the card of.
pub(super) fn feature_of(id: &str) -> Option<Kind> {
    Some(match id {
        "extrude" => Kind::Extrude,
        "revolve" => Kind::Revolve,
        "fillet" => Kind::Fillet,
        "chamfer" => Kind::Chamfer,
        "hole" => Kind::Hole,
        "pattern" | "pattern_circular" => Kind::Pattern,
        "mirror" => Kind::Mirror,
        "transform" => Kind::Transform,
        "boolean" | "bool_subtract" | "bool_intersect" => Kind::Boolean,
        "cut" => Kind::Cut,
        _ => return None,
    })
}

fn works(id: &str) -> bool {
    mode_of(id).is_some()
        || feature_of(id).is_some()
        || matches!(
            id,
            "sk_poly_inscribed"
                | "sk_poly_circumscribed"
                | "sk_length"
                | "sk_radius"
                | "sk_angdist"
                | "sketch"
                | "sk_text"
                | "sk_svg"
                | "sk_construct"
                | "sk_delete"
                | "edit_feature"
                | "delete"
                | "delete_body"
                | "rename"
                | "constrain"
        )
}

impl App {
    fn offer_picked(&self, bodies: usize) -> Picked {
        if let Some(f) = &self.design.draft {
            return match self.design.selection.as_slice() {
                [] => Picked::SketchNothing,
                [i] => match f.entities.get(*i).map(|e| e.kind) {
                    Some(EntityType::Line) => Picked::SketchLine,
                    Some(EntityType::Point) => Picked::SketchPoint,
                    _ => Picked::SketchCurve,
                },
                _ => Picked::TwoEntities,
            };
        }
        let shape = |b: usize| self.design.shapes.as_ref()?.get(b);
        match &self.design.solid {
            pick::Solid::Face(b, f) => {
                let flat = shape(*b).is_some_and(|s| s.1.plane(*f).is_some());
                return if flat { Picked::FacePlanar } else { Picked::FaceCurved };
            }
            pick::Solid::Edge(b, set) => {
                let edge = set.last().and_then(|&n| shape(*b)?.1.edges.get(n));
                let straight = edge.is_none_or(|e| pick::is_straight(&e.points));
                return if straight { Picked::EdgeStraight } else { Picked::EdgeRound };
            }
            pick::Solid::Vertex(..) => return Picked::Vertex,
            pick::Solid::Body(_) | pick::Solid::None => {}
        }
        if self.design.row.is_some() {
            Picked::SketchProfile
        } else if self.design.body_row.is_some_and(|i| i < bodies) {
            Picked::Body
        } else {
            Picked::Nothing
        }
    }

    fn solid_header(&self, picked: Picked) -> String {
        let body = self.tr("Body %d").replace("%d", &(self.design.solid.body().unwrap_or(0) + 1).to_string());
        let (text, number) = match &self.design.solid {
            pick::Solid::Face(_, f) => ("Flat face %d of %s", Some(*f)),
            pick::Solid::Edge(_, set) if picked == Picked::EdgeRound => ("Circular edge %d of %s", set.last().copied()),
            pick::Solid::Edge(_, set) => ("Straight edge %d of %s", set.last().copied()),
            _ => ("Vertex of %s", None),
        };
        let mut text = self.tr(text);
        if let Some(n) = number {
            text = text.replace("%d", &n.to_string());
        }
        text.replace("%s", &body)
    }

    pub(super) fn design_menu(
        &mut self,
        response: &Response,
        d: &Document,
        bodies: &Result<Vec<Body>, &'static str>,
    ) -> Result<(), String> {
        // In a tool the right button ends the gesture instead.
        if self.design.draft.is_some() && self.design.session.mode != Mode::Select {
            return Ok(());
        }
        let count = bodies.as_ref().map_or(0, Vec::len);
        let picked = self.offer_picked(count);
        let sketching = self.design.draft.is_some();
        let sketches = d.recipe.features.iter().filter(|f| f.kind == Kind::Sketch).count();
        let mut chosen = None;
        let mut hint = None;
        response.context_menu(|ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            ui.set_min_width(220.);
            let header = match picked {
                Picked::Nothing => self.tr("Nothing selected"),
                Picked::Body => {
                    let name = self.tr("Body %d").replace("%d", &(self.design.body_row.unwrap_or(0) + 1).to_string());
                    self.tr("%s — solid body").replace("%s", &name)
                }
                Picked::FacePlanar | Picked::FaceCurved | Picked::EdgeStraight | Picked::EdgeRound | Picked::Vertex => {
                    self.solid_header(picked)
                }
                Picked::SketchProfile => self.tr("Sketch profile"),
                Picked::SketchNothing => self.tr("Sketch — nothing selected"),
                Picked::SketchLine => self.tr("Sketch line"),
                Picked::SketchCurve => self.tr("Sketch curve"),
                Picked::SketchPoint => self.tr("Sketch point"),
                Picked::TwoEntities => {
                    let n = self.design.selection.len();
                    self.cat.plural("%d sketch entity", "%d sketch entities", n as u32).replace("%d", &n.to_string())
                }
            };
            ui.add_enabled(false, Button::new(header));
            ui.separator();
            let bit = 1u32 << picked as u32;
            let applies = |v: &Verb| v.accepts & bit != 0 && v.bodies <= count && v.sketches <= sketches;
            let all: Vec<Verb> = verbs().filter(|v| v.sketching == sketching).collect();
            let mut item = |ui: &mut Ui, app: &Self, v: &Verb| {
                let mut text = app.cat.context("Design", v.name).to_owned();
                let on = applies(v) && works(v.id);
                if !applies(v) && !v.refusal.is_empty() {
                    text = format!("{text}   —   {}", app.tr(v.refusal));
                }
                let mut button = Button::new(text);
                if !v.key.is_empty() {
                    button = button.shortcut_text(v.key);
                }
                let r = ui.add_enabled(on, button);
                if r.hovered() && !v.hint.is_empty() {
                    hint = Some(app.tr(v.hint));
                }
                if r.clicked() {
                    chosen = Some(v.id);
                    ui.close();
                }
            };
            for v in all.iter().filter(|v| v.row == 8 && v.accepts & bit != 0) {
                item(ui, self, v);
            }
            for (row, name) in ROWS.iter().enumerate().take(8) {
                let family: Vec<&Verb> = all.iter().filter(|v| v.row == row).collect();
                if family.is_empty() {
                    continue;
                }
                let title = self.cat.context("Design", name).to_owned();
                if !family.iter().any(|v| applies(v)) {
                    let why = family.iter().find(|v| v.accepts & bit != 0 && !v.refusal.is_empty());
                    let title = match why {
                        Some(v) => format!("{title}   —   {}", self.tr(v.refusal)),
                        None if picked == Picked::Nothing => {
                            format!("{title}   —   {}", self.tr("select something first"))
                        }
                        None => title,
                    };
                    ui.add_enabled(false, Button::new(title));
                    continue;
                }
                ui.menu_button(title, |ui| {
                    let mut grouped: Vec<&str> = vec![];
                    for v in family.iter().filter(|v| v.accepts & bit != 0) {
                        if v.family.is_empty() {
                            item(ui, self, v);
                        } else if !grouped.contains(&v.family) {
                            grouped.push(v.family);
                            ui.menu_button(self.cat.context("Design", v.family), |ui| {
                                for w in family.iter().filter(|w| w.family == v.family && w.accepts & bit != 0) {
                                    item(ui, self, w);
                                }
                            });
                        }
                    }
                });
            }
        });
        if let Some(hint) = hint {
            self.design.say(hint);
        }
        match chosen {
            Some(id) => self.run_verb(id, d, bodies),
            None => Ok(()),
        }
    }

    fn run_verb(&mut self, id: &str, d: &Document, bodies: &Result<Vec<Body>, &'static str>) -> Result<(), String> {
        if let Some(mode) = mode_of(id) {
            if mode == Mode::Polygon {
                self.design.polygon.0 = id.strip_prefix("sk_poly_").and_then(|n| n.parse().ok()).unwrap_or(6);
            }
            let result = self.design.tool(mode);
            self.design_report(result);
        } else if let Some(kind) = feature_of(id) {
            self.open_card(d, bodies, kind);
            if let Some(card) = &mut self.design.card {
                match id {
                    "bool_subtract" => card.feature.mode = orca_cad::BooleanMode::Cut,
                    "bool_intersect" => card.feature.mode = orca_cad::BooleanMode::Intersect,
                    _ => {}
                }
            }
            if id == "pattern_circular"
                && let Some(card) = &mut self.design.card
            {
                card.feature.pattern_circular = true;
            }
        } else {
            match id {
                "sketch" => self.new_sketch(d),
                "sk_text" => self.open_design_text(d)?,
                "sk_svg" => self.import_svg(d)?,
                "sk_construct" => {
                    self.design.toggle_construction();
                }
                "sk_delete" => self.design.delete_picked(),
                "sk_poly_inscribed" => self.design.polygon.1 = false,
                "sk_poly_circumscribed" => self.design.polygon.1 = true,
                "sk_length" | "sk_radius" | "sk_angdist" => {
                    let result = self.design.edit_value();
                    self.design_report(result);
                }
                "edit_feature" => self.edit_feature(d),
                "constrain" => self.edit_feature(d),
                "delete" => self.delete_feature(d)?,
                "delete_body" => self.delete_body(d)?,
                "rename" => self.start_rename(d),
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_verbs_that_work_are_in_the_table() {
        let all: Vec<Verb> = verbs().collect();
        assert_eq!(all.len(), include_str!("offer.tsv").lines().count());
        assert_eq!(all.iter().filter(|v| mode_of(v.id).is_some()).count(), 36);
        for id in ["sketch", "extrude", "sk_text", "sk_svg", "sk_delete", "delete_body"] {
            assert!(all.iter().any(|v| v.id == id && works(v.id)), "{id}");
        }
    }
}
