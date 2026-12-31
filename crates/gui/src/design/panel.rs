//! The tool bar, the cards at the left and the keys of the page.
use super::*;
use crate::controls::Tip;
use orca_cad::{SketchConstraintType as Constraint, SketchPlane};
use session::Mode;

/// The variable that is typed: its old name when it is changed, its name and its expression.
pub(super) struct Variable {
    old: Option<String>,
    name: String,
    expression: String,
}

/// The buttons of the CONSTRAIN group, in their order.
const RELATIONS: [(&str, &str, Constraint); 20] = [
    ("design_c_horizontal", "Horizontal", Constraint::Horizontal),
    ("design_c_vertical", "Vertical", Constraint::Vertical),
    ("design_c_parallel", "Parallel", Constraint::Parallel),
    ("design_c_perpendicular", "Perpendicular", Constraint::Perpendicular),
    ("design_c_coincident", "Coincident", Constraint::Coincident),
    ("design_c_equal", "Equal length", Constraint::EqualLength),
    ("design_c_equal_radius", "Equal radius", Constraint::EqualRadius),
    ("design_c_collinear", "Collinear", Constraint::Collinear),
    ("design_c_concentric", "Concentric", Constraint::Concentric),
    ("design_c_tangent", "Tangent", Constraint::Tangent),
    ("design_c_midpoint", "Midpoint", Constraint::Midpoint),
    ("design_c_symmetric", "Symmetric", Constraint::Symmetric),
    ("design_c_sym_v", "Symmetric about the vertical axis", Constraint::SymmetricAboutY),
    ("design_c_sym_h", "Symmetric about the horizontal axis", Constraint::SymmetricAboutX),
    ("design_c_angle", "Angle", Constraint::Angle),
    ("design_c_radius", "Radius", Constraint::Radius),
    ("design_c_diameter", "Diameter", Constraint::Diameter),
    ("design_c_fix", "Fix point (anchor in place)", Constraint::Fix),
    ("design_c_dist_x", "Horizontal distance", Constraint::DistanceX),
    ("design_c_dist_y", "Vertical distance", Constraint::DistanceY),
];

impl Design {
    /// Waits for the click on a plane.
    pub(super) fn choose_plane(&mut self) {
        if self.draft.is_some() {
            return;
        }
        if self.card.is_some() {
            return self.say("Finish or cancel what is open first");
        }
        self.session.choosing = true;
        self.failed = false;
    }
}

impl App {
    /// A picture button of the tool bar or a card, in a cell of its own.
    fn design_button(&mut self, ui: &mut Ui, icon: &str, side: f32, picture: f32, on: bool, tip: &str) -> bool {
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(side), if on { Sense::click() } else { Sense::hover() });
        if on && r.hovered() {
            ui.painter().rect_filled(rect, 4., look::Look::of(ui).hover);
        }
        if let Some(image) = self.icon(icon) {
            let image = image.fit_to_exact_size(Vec2::splat(picture));
            let image = if on { image } else { image.tint(Color32::from_white_alpha(90)) };
            image.paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(picture)));
        }
        let tip = self.tr(tip);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, &tip));
        r.tip(tip.clone()).clicked() && on
    }

    /// Sketch: on the picked face when it is flat, else wait for a click.
    pub(super) fn new_sketch(&mut self, d: &Document) {
        let flat = matches!(self.design.solid, pick::Solid::Face(b, f)
            if self.design.shapes.as_ref().and_then(|s| s.get(b)?.1.plane(f)).is_some());
        if flat && self.design.draft.is_none() && self.design.card.is_none() {
            self.sketch_on_face(d);
        } else {
            self.design.choose_plane();
        }
    }

    pub(super) fn sketch_on(&mut self, d: &Document, base: usize) {
        let mut plane: SketchPlane = planes::plane(base);
        plane.origin = self.design_origin(d);
        let number = d.recipe.features.len() + 1;
        let name = format!("{} {number}", self.tr("Sketch"));
        self.design.open_sketch(Feature { name, plane, ..Default::default() }, None);
        let text = self.tr("Sketch plane: %s — pick a tool").replace("%s", planes::NAMES[base]);
        self.design.say(text);
    }

    pub(super) fn confirm_sketch(&mut self, d: &Document) -> Result<(), String> {
        let result = self.design.accept_entry();
        self.design_report(result);
        let Some((sketch, index)) = self.design.close_sketch() else { return Ok(()) };
        if sketch.entities.is_empty() && sketch.profile.points.is_empty() && sketch.imported_regions.is_empty() {
            let text = self.tr("Sketch empty — nothing committed");
            self.design.fail(text);
            return Ok(());
        }
        let mut next = d.clone();
        next.origin = self.design_origin(d);
        let dims = sketch.entity_constraints.len();
        let done = match index.filter(|&i| i < next.recipe.features.len()) {
            Some(i) => {
                next.recipe.features[i] = sketch;
                self.design.row = Some(i);
                "Sketch updated"
            }
            None => {
                self.design.row = Some(next.recipe.features.len());
                next.recipe.features.push(sketch);
                "Sketch created — select it, then right-click to Extrude"
            }
        };
        self.editor.keep_design(&next)?;
        self.design.view.stamp += 1;
        let text = if done.starts_with("Sketch created") && dims > 0 {
            let [one, many] = [
                "Sketch created (%zu driving dim) — select it, then right-click to Extrude",
                "Sketch created (%zu driving dims) — select it, then right-click to Extrude",
            ];
            self.cat.plural(one, many, dims as u32).replace("%zu", &dims.to_string())
        } else {
            self.tr(done)
        };
        self.design.say(text);
        Ok(())
    }

    fn confirm(&mut self, d: &Document) -> Result<(), String> {
        if self.design.draft.is_some() { self.confirm_sketch(d) } else { self.confirm_card(d) }
    }

    fn cancel(&mut self) {
        if self.design.draft.is_some() {
            self.design.close_sketch();
        }
        self.design.card = None;
        self.design.session.choosing = false;
        self.design.status.clear();
        self.design.failed = false;
        self.design.view.stamp += 1;
    }

    pub(super) fn design_keys(
        &mut self,
        ctx: &Context,
        d: &Document,
        bodies: &Result<Vec<Body>, &'static str>,
    ) -> Result<(), String> {
        if ctx.wants_keyboard_input() || self.design.variable.is_some() {
            return Ok(());
        }
        if self.design.draft.is_none() && self.section_keys(ctx) {
            return Ok(());
        }
        let pressed = |key, m: Modifiers| ctx.input_mut(|i| i.consume_key(m, key));
        if pressed(Key::Z, Modifiers::COMMAND) || pressed(Key::Y, Modifiers::COMMAND) {
            let redo = ctx.input(|i| i.key_down(Key::Y));
            if self.design.draft.is_some() && !redo {
                self.design.undo_sketch();
            } else {
                self.design.history(&mut self.editor, if redo { "redo" } else { "undo" })?;
                self.design.view.stamp += 1;
            }
            return Ok(());
        }
        if pressed(Key::P, Modifiers::COMMAND | Modifiers::SHIFT) {
            return self.send_to_plate(bodies.as_deref().unwrap_or_default());
        }
        if pressed(Key::B, Modifiers::COMMAND | Modifiers::SHIFT) {
            self.design.bed_hidden = !self.design.bed_hidden;
            self.design.view.stamp += 1;
        }
        if pressed(Key::O, Modifiers::COMMAND | Modifiers::SHIFT) {
            self.design.origin = !self.design.origin;
        }
        if pressed(Key::Home, Modifiers::NONE) {
            self.design_view("view_cad_iso");
            let text = self.tr("Axonometric view, fitted");
            self.design.say(text);
        }
        if pressed(Key::Enter, Modifiers::NONE) {
            if self.design.draft.is_some() && self.design.finish_chain() {
                return Ok(());
            }
            if self.design.draft.is_some() && self.design.session.op.ready(self.design.session.mode) {
                let result = self.design.confirm_op();
                self.design_report(result);
                return Ok(());
            }
            if self.design.draft.is_some() || self.design.card.is_some() {
                return self.confirm(d);
            }
        }
        if pressed(Key::Escape, Modifiers::NONE) {
            // One thing at a time: the value, the points down, the tool, the sketch.
            if self.design.session.entry.is_some() {
                self.design.cancel_entry();
            } else if !self.design.session.points.is_empty() {
                self.design.session.points.clear();
            } else if self.design.session.op.step(self.design.session.mode) > 0 {
                self.design.session.op = Default::default();
                self.design.selection.clear();
            } else if self.design.draft.is_some() && self.design.session.mode != Mode::Select {
                let result = self.design.tool(Mode::Select);
                self.design_report(result);
            } else if !self.design.selection.is_empty() {
                self.design.selection.clear();
            } else {
                self.design.solid = Default::default();
                self.design.view.stamp += 1;
                self.cancel();
                self.design.row = None;
                self.design.body_row = None;
            }
        }
        if pressed(Key::Delete, Modifiers::NONE) || pressed(Key::Backspace, Modifiers::NONE) {
            if let tools::Selection::Badge(i) = self.design.tools.selection {
                self.design.delete_constraint(i);
            } else if self.design.draft.is_some() {
                self.design.delete_picked();
            } else if self.design.row.is_some() {
                self.delete_feature(d)?;
            }
        }
        if self.design.draft.is_some() {
            for (key, mode) in Mode::KEYS {
                if pressed(key, Modifiers::NONE) {
                    let result = self.design.tool(mode);
                    self.design_report(result);
                }
            }
            if pressed(Key::G, Modifiers::NONE) {
                let result = self.design.tool(Mode::Polygon);
                self.design_report(result);
            }
            if pressed(Key::V, Modifiers::NONE) {
                let result = self.design.edit_value();
                self.design_report(result);
            }
            if pressed(Key::Q, Modifiers::NONE) {
                self.design.toggle_construction();
            }
            if pressed(Key::N, Modifiers::NONE) && self.look_normal() {
                let text = self.tr("Normal to the sketch plane");
                self.design.say(text);
            }
            return Ok(());
        }
        if pressed(Key::S, Modifiers::SHIFT) {
            self.new_sketch(d);
        }
        if pressed(Key::F, Modifiers::NONE) {
            self.place_on_face();
        }
        if pressed(Key::F2, Modifiers::NONE) {
            self.start_rename(d);
        }
        if pressed(Key::B, Modifiers::SHIFT) {
            self.open_card(d, bodies, Kind::Boolean);
        }
        for (key, kind) in [
            (Key::E, Kind::Extrude),
            (Key::R, Kind::Revolve),
            (Key::F, Kind::Fillet),
            (Key::H, Kind::Hole),
            (Key::N, Kind::Pattern),
            (Key::Z, Kind::Mirror),
            (Key::Y, Kind::Transform),
            (Key::X, Kind::Cut),
        ] {
            if pressed(key, Modifiers::SHIFT) {
                self.open_card(d, bodies, kind);
            }
        }
        if pressed(Key::P, Modifiers::NONE) {
            self.design.origin = !self.design.origin;
            let text = self.tr(if self.design.origin { "Origin planes shown" } else { "Origin planes hidden" });
            self.design.say(text);
        }
        Ok(())
    }

    pub(super) fn design_bar(
        &mut self,
        ui: &mut Ui,
        d: &Document,
        bodies: &Result<Vec<Body>, &'static str>,
    ) -> Result<(), String> {
        let fill = look::Look::of(ui).pick(0xEEEEEE, 0x36363C);
        let mut result = Ok(());
        TopBottomPanel::top("design_bar")
            .exact_height(50.)
            .show_separator_line(true)
            .frame(Frame::new().fill(fill).inner_margin(Margin::symmetric(7, 5)))
            .show_inside(ui, |ui| {
                ScrollArea::horizontal().show(ui, |ui| {
                    ui.horizontal_centered(|ui| result = self.bar_row(ui, d, bodies));
                });
            });
        result
    }

    fn bar_row(&mut self, ui: &mut Ui, d: &Document, bodies: &Result<Vec<Body>, &'static str>) -> Result<(), String> {
        ui.spacing_mut().item_spacing = vec2(3., 0.);
        let count = bodies.as_ref().map_or(0, Vec::len);
        let sketching = self.design.draft.is_some();
        if self.design_button(ui, "design_new", 40., 34., true, "New Design — clear the feature tree") {
            self.cancel();
            self.design.reset_body_view();
            self.editor.keep_design(&Document::default())?;
        }
        if self.design_button(ui, "design_step", 40., 34., !sketching, "Import STEP (editable B-rep solid)") {
            self.pick_import(d, true)?;
        }
        let tip = "Import mesh (STL/OBJ) as an editable B-rep solid";
        if self.design_button(ui, "design_import_mesh", 40., 34., !sketching, tip) {
            self.pick_import(d, false)?;
        }
        if self.design_button(ui, "design_export", 40., 34., !sketching, "Export STEP…") {
            self.export_step(bodies.as_deref().unwrap_or_default())?;
        }
        bar_separator(ui);
        if sketching {
            self.sketch_bar(ui);
        } else {
            if self.design_button(ui, "design_new_sketch", 40., 34., true, "Create a new sketch") {
                self.new_sketch(d);
            }
            bar_separator(ui);
            if self.design_button(ui, "toolbar_flatten", 40., 34., count > 0, "Place on face") {
                self.place_on_face();
            }
            if self.design_button(ui, "split_parts", 40., 34., count > 0, "Section view") {
                self.toggle_section(bodies.as_deref().unwrap_or_default());
            }
            if self.design_button(ui, "design_mirror", 40., 34., self.design.section.is_some(), "Flip section") {
                self.flip_section();
            }
        }
        // The right end: how the bodies go to the plate, and the answers of what is open.
        let open = self.design.draft.is_some() || self.design.card.is_some() || self.design.session.choosing;
        let needed = if open { 205. } else { 72. };
        ui.add_space((ui.available_width() - needed).max(4.));
        if !sketching {
            let separate = self.desktop.text("design_commit_mode") == "bodies";
            let tip = if separate { "Commit to Plate (as bodies)" } else { "Commit to Plate" };
            if self.design_button(ui, "toolbar_add_plate", 40., 34., true, tip) {
                if count == 0 {
                    let text = self.tr("Nothing to commit — add a feature first");
                    self.design.say(text);
                } else {
                    self.send_to_plate(bodies.as_deref().unwrap_or_default())?;
                }
            }
            let arrow = self.icon("drop_down").map_or_else(
                || Button::new("⏷"),
                |im| Button::image(im.fit_to_exact_size(Vec2::splat(16.))).frame(false),
            );
            let tip = self.tr("Choose how Commit to Plate sends the bodies");
            containers::menu::MenuButton::from_button(arrow)
                .ui(ui, |ui| {
                    for (i, mode) in ["Commit to Plate", "Commit to Plate (as bodies)"].iter().enumerate() {
                        if ui.selectable_label(i == usize::from(separate), self.tr(mode)).clicked() {
                            self.set_commit_mode(i == 1);
                            ui.close();
                        }
                    }
                })
                .0
                .tip(tip);
        }
        if open {
            ui.add_space(8.);
            let ready = !self.design.session.choosing;
            if crate::controls::button(ui, ready, true, &self.tr("Confirm"), vec2(63., 24.)).clicked() {
                self.confirm(d)?;
            }
            ui.add_space(6.);
            if crate::controls::button(ui, true, false, &self.tr("Cancel"), vec2(58., 24.)).clicked() {
                self.cancel();
            }
        }
        Ok(())
    }

    fn sketch_bar(&mut self, ui: &mut Ui) {
        let caption = |ui: &mut Ui, text: String| {
            let soft = look::Look::of(ui).soft;
            ui.label(RichText::new(text).font(look::bold(ui, 12.)).color(soft));
            ui.add_space(8.);
        };
        caption(ui, self.tr("SKETCH"));
        let mut construction = self.design.session.construction;
        if ui.add(crate::controls::Checkbox::new(&mut construction, self.tr("Construction"))).changed() {
            let converted = self.design.toggle_construction();
            if converted > 0 {
                let one = "Converted %d entity between construction and real geometry";
                let many = "Converted %d entities between construction and real geometry";
                let text = self.cat.plural(one, many, converted as u32).replace("%d", &converted.to_string());
                self.design.say(text);
            }
        }
        bar_separator(ui);
        let picked = !self.design.selection.is_empty();
        if self.design_button(ui, "design_delete", 40., 34., picked, "Delete selected") {
            self.design.delete_picked();
        }
        ui.add_space(6.);
        caption(ui, self.tr("CONSTRAIN"));
        for (icon, tip, kind) in RELATIONS {
            if self.design_button(ui, icon, 40., 30., true, tip) {
                match self.design.apply_constraint(kind) {
                    Ok(true) => {
                        let text =
                            self.tr("Applied constraint  ·  its badge is on the sketch — click the badge to remove it");
                        self.design.say(text);
                    }
                    Ok(false) => {}
                    Err(e) => self.design_report(Err(e)),
                }
            }
        }
    }

    pub(super) fn design_panel(
        &mut self,
        ui: &mut Ui,
        d: &Document,
        bodies: &Result<Vec<Body>, &'static str>,
    ) -> Result<(), String> {
        let look = look::Look::of(ui);
        let mut result = Ok(());
        SidePanel::left("design_panel")
            .resizable(false)
            .exact_width(469.)
            .frame(Frame::new().fill(look.pick(0xFBFBFB, 0x2D2D31)))
            .show_inside(ui, |ui| {
                let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.), Sense::hover());
                ui.painter().rect_filled(bar, 0., look.pane);
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    Frame::new().inner_margin(Margin::symmetric(9, 10)).show(ui, |ui| {
                        let title = RichText::new(self.tr("Design")).font(look::bold(ui, 16.)).color(look.text);
                        ui.horizontal(|ui| {
                            ui.add_space(4.);
                            ui.label(title);
                        });
                        ui.add_space(10.);
                        result = self.cards(ui, d, bodies);
                    });
                });
            });
        result
    }

    fn cards(&mut self, ui: &mut Ui, d: &Document, bodies: &Result<Vec<Body>, &'static str>) -> Result<(), String> {
        if let Some(f) = self.design.draft.clone() {
            self.card(ui, "design_sketch", f.name.clone(), |app, ui| {
                let plane = match &app.design.session.face {
                    Some(face) => face.clone(),
                    None => d_plane(&f.plane).to_owned(),
                };
                ui.label(app.tr("Sketch plane: %s.\nPick a tool, or press Menu for the list.").replace("%s", &plane));
                Ok(())
            })?;
            let title = self.tr("Constraints (%d)").replace("%d", &f.entity_constraints.len().to_string());
            self.card(ui, "design_constrain", title, |app, ui| {
                app.constraint_rows(ui, &f);
                Ok(())
            })?;
        }
        if let Some(card) = &self.design.card {
            let (icon, name) = (card::icon_of(card.feature.kind), card.feature.name.clone());
            self.card(ui, icon, name, |app, ui| {
                app.card_rows(ui, d);
                Ok(())
            })?;
        }
        self.tree_card(ui, d)?;
        if let Ok(list) = bodies
            && !list.is_empty()
        {
            self.bodies_card(ui, d, list)?;
        }
        if let Err(e) = bodies {
            ui.colored_label(Color32::RED, self.tr(e));
        }
        self.variables_card(ui, d)
    }

    fn card(
        &mut self,
        ui: &mut Ui,
        icon: &str,
        title: String,
        add: impl FnOnce(&mut Self, &mut Ui) -> Result<(), String>,
    ) -> Result<(), String> {
        self.card_with(ui, icon, title, |_, _| Ok(()), add)
    }

    /// A card with its picture, its title and the buttons at the right of the title.
    fn card_with(
        &mut self,
        ui: &mut Ui,
        icon: &str,
        title: String,
        head: impl FnOnce(&mut Self, &mut Ui) -> Result<(), String>,
        add: impl FnOnce(&mut Self, &mut Ui) -> Result<(), String>,
    ) -> Result<(), String> {
        let look = look::Look::of(ui);
        let mut result = Ok(());
        Frame::new().stroke(Stroke::new(1., look.line)).corner_radius(4).inner_margin(Margin::symmetric(11, 8)).show(
            ui,
            |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.set_min_height(29.);
                    if let Some(image) = self.icon(icon) {
                        ui.add(image.fit_to_exact_size(Vec2::splat(15.)));
                    }
                    ui.add_space(9.);
                    ui.label(RichText::new(title).font(look::bold(ui, look::TEXT)).color(look.text));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| result = head(self, ui));
                });
                ui.separator();
                ui.add_space(6.);
                if result.is_ok() {
                    result = add(self, ui);
                }
            },
        );
        ui.add_space(9.);
        result
    }

    fn constraint_rows(&mut self, ui: &mut Ui, f: &Feature) {
        if f.entity_constraints.is_empty() {
            ui.label(self.tr("No constraints yet"));
            return;
        }
        Frame::new()
            .stroke(Stroke::new(1., look::Look::of(ui).text))
            .corner_radius(3)
            .inner_margin(Margin::same(3))
            .show(ui, |ui| {
                for (i, c) in f.entity_constraints.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.set_min_height(27.);
                        ui.add_space(4.);
                        if let Some(image) = self.icon(constraint_icon(c.kind)) {
                            ui.add(image.fit_to_exact_size(Vec2::splat(14.)));
                        }
                        ui.add_space(6.);
                        let picked = self.design.tools.selection == tools::Selection::Badge(i);
                        let text = self.constraint_label(f, c);
                        if ui.selectable_label(picked, text).clicked() {
                            self.design.tools.selection = tools::Selection::Badge(i);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if self.design_button(ui, "design_delete", 20., 14., true, "Delete constraint") {
                                self.design.delete_constraint(i);
                            }
                            if self.design_button(ui, "design_zoom", 20., 14., true, "Zoom to selection") {
                                self.design.tools.selection = tools::Selection::Badge(i);
                            }
                        });
                    });
                }
            });
    }

    /// `DesignPanel::constraint_label`
    fn constraint_label(&self, f: &Feature, d: &orca_cad::SketchEntityConstraintDef) -> String {
        use orca_cad::SketchPointRole as Role;
        let tag = |index: i32, role| {
            if f.entities.get(index as usize).is_none() {
                return String::new();
            }
            let end = match role {
                Role::P0 => "·P0".to_owned(),
                Role::P1 => "·P1".to_owned(),
                Role::Center => self.tr("·Ctr"),
            };
            // A live sketch has no feature yet, so the original calls every entity "E".
            format!("E{index}{end}")
        };
        let name = |s: &str| self.cat.context("Sketch Constraint", s).to_owned();
        let two = |word: String| {
            if d.eb >= 0 {
                format!("{word} {} — {}", tag(d.ea, d.ra), tag(d.eb, d.rb))
            } else {
                format!("{word} {}", tag(d.ea, d.ra))
            }
        };
        let value = || session::number(d.value);
        match d.kind {
            Constraint::Fix => self.tr("Fix %s").replace("%s", &tag(d.ea, d.ra)),
            Constraint::Coincident => two(name("Coincident")),
            Constraint::Horizontal => two(name("Horizontal")),
            Constraint::Vertical => two(name("Vertical")),
            Constraint::Distance => format!("{} = {}", two(self.tr("Distance")), value()),
            Constraint::EqualLength => two(name("Equal")),
            Constraint::Parallel => two(name("Parallel")),
            Constraint::Perpendicular => two(name("Perpendicular")),
            Constraint::Concentric => two(name("Concentric")),
            Constraint::Tangent => two(name("Tangent")),
            Constraint::Midpoint => two(name("Midpoint")),
            Constraint::Angle => format!("{} = {:.1}°", two(name("Angle")), d.value.to_degrees()),
            Constraint::Radius => format!("{} {} = {}", name("Radius"), tag(d.ea, d.ra), value()),
            Constraint::Diameter => format!("{} {} = {}", name("Diameter"), tag(d.ea, d.ra), value()),
            Constraint::PointOnLine => two(self.tr("On line")),
            Constraint::PointOnObject => two(self.tr("On edge")),
            _ => self.tr("Constraint"),
        }
    }

    fn tree_card(&mut self, ui: &mut Ui, d: &Document) -> Result<(), String> {
        let title = self.tr("Feature tree");
        let row = self.design.row;
        self.card_with(
            ui,
            "design_sketch",
            title,
            |app, ui| {
                app.design_button(ui, "color_palette", 26., 18., false, "Check interference — find overlapping bodies");
                ui.add_space(12.);
                let last = d.recipe.features.len().saturating_sub(1);
                if app.design_button(ui, "design_movedown", 26., 16., row.is_some_and(|i| i < last), "Move down") {
                    app.move_feature(d, 1)?;
                }
                if app.design_button(ui, "design_moveup", 26., 16., row.is_some_and(|i| i > 0), "Move up") {
                    app.move_feature(d, -1)?;
                }
                Ok(())
            },
            |app, ui| {
                let origin = app.design.origin;
                if app.pinned_row(ui, "design_plane", "Origin", origin) {
                    app.design.origin = !origin;
                }
                let bed = !app.design.bed_hidden;
                if app.pinned_row(ui, "design_bed", "Bed", bed) {
                    app.design.bed_hidden = bed;
                    app.design.view.stamp += 1;
                }
                ui.add_space(8.);
                app.feature_rows(ui, d)
            },
        )
    }

    /// The rows of the origin and the bed, which show and hide. True when the eye is clicked.
    fn pinned_row(&mut self, ui: &mut Ui, icon: &str, name: &str, shown: bool) -> bool {
        let mut clicked = false;
        ui.horizontal(|ui| {
            ui.set_min_height(27.);
            if let Some(image) = self.icon(icon) {
                ui.add(image.fit_to_exact_size(Vec2::splat(14.)));
            }
            ui.add_space(8.);
            let look = look::Look::of(ui);
            ui.label(RichText::new(self.tr(name)).color(if shown {
                look.text
            } else {
                look.text.gamma_multiply(0.45)
            }));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(16.);
                let (icon, tip) = if shown { ("design_eye", "Hide") } else { ("design_eye_off", "Show") };
                clicked = self.design_button(ui, icon, 20., 15., true, tip);
            });
        });
        clicked
    }

    fn list(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
        let look = look::Look::of(ui);
        Frame::new().stroke(Stroke::new(1., look.text)).corner_radius(3).inner_margin(Margin::symmetric(6, 0)).show(
            ui,
            |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(27.);
                add(ui);
            },
        );
    }

    fn feature_rows(&mut self, ui: &mut Ui, d: &Document) -> Result<(), String> {
        enum Do {
            Edit,
            Eye,
            Delete,
        }
        let mut chosen = None;
        Self::list(ui, |ui| {
            for (i, f) in d.recipe.features.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.set_min_height(27.);
                    if let Some(image) = self.icon(card::icon_of(f.kind)) {
                        ui.add(image.fit_to_exact_size(Vec2::splat(14.)));
                    }
                    ui.add_space(6.);
                    let shown = f.enabled && !self.design.hidden.contains(&i);
                    let name = if f.name.is_empty() { format!("{:?} {}", f.kind, i + 1) } else { f.name.clone() };
                    let look = look::Look::of(ui);
                    let text =
                        RichText::new(name).color(if shown { look.text } else { look.text.gamma_multiply(0.45) });
                    let r = ui.selectable_label(self.design.row == Some(i), text);
                    if r.clicked() {
                        self.design.row = Some(i);
                        self.design.body_row = None;
                        self.design.solid = Default::default();
                        self.design.view.stamp += 1;
                    }
                    if r.double_clicked() {
                        chosen = Some((i, Do::Edit));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.design_button(ui, "design_delete", 20., 15., true, "Delete") {
                            chosen = Some((i, Do::Delete));
                        }
                        let (icon, tip) = if shown { ("design_eye", "Hide") } else { ("design_eye_off", "Show") };
                        if self.design_button(ui, icon, 20., 15., true, tip) {
                            chosen = Some((i, Do::Eye));
                        }
                        if self.design_button(ui, "design_edit", 20., 15., true, "Edit") {
                            chosen = Some((i, Do::Edit));
                        }
                    });
                });
            }
        });
        let Some((i, action)) = chosen else { return Ok(()) };
        self.design.row = Some(i);
        match action {
            Do::Edit => self.edit_feature(d),
            Do::Delete => self.delete_feature(d)?,
            Do::Eye => {
                // A sketch is only shown or not; a step of the solid is built or not.
                if d.recipe.features[i].kind == Kind::Sketch {
                    if !self.design.hidden.remove(&i) {
                        self.design.hidden.insert(i);
                    }
                } else {
                    let mut next = d.clone();
                    next.recipe.features[i].enabled = !next.recipe.features[i].enabled;
                    self.editor.keep_design(&next)?;
                    self.design.view.stamp += 1;
                }
            }
        }
        Ok(())
    }

    pub(super) fn edit_feature(&mut self, d: &Document) {
        let Some(i) = self.design.row else { return };
        let Some(f) = d.recipe.features.get(i) else { return };
        if self.design.draft.is_some() || self.design.card.is_some() {
            let text = self.tr("Finish or cancel what is open first");
            return self.design.say(text);
        }
        if f.kind == Kind::Sketch {
            self.design.open_sketch(f.clone(), Some(i));
        } else {
            self.design.card = Some(card::Card { feature: f.clone(), edit: Some(i) });
        }
        self.design.view.stamp += 1;
    }

    pub(super) fn delete_feature(&mut self, d: &Document) -> Result<(), String> {
        let Some(i) = self.design.row.filter(|&i| i < d.recipe.features.len()) else { return Ok(()) };
        let mut next = d.clone();
        remove_feature(&mut next, i);
        self.editor.keep_design(&next)?;
        self.design.row = None;
        self.design.hidden.clear();
        self.design.card = None;
        self.design.view.stamp += 1;
        Ok(())
    }

    fn move_feature(&mut self, d: &Document, delta: isize) -> Result<(), String> {
        let Some(i) = self.design.row else { return Ok(()) };
        let Some(j) = i.checked_add_signed(delta).filter(|&j| j < d.recipe.features.len()) else { return Ok(()) };
        let mut next = d.clone();
        if !swap_features(&mut next, i, j) {
            let (user, used) = if delta < 0 { (i, j) } else { (j, i) };
            let reason = self
                .tr("\"%1%\" uses \"%2%\", so it cannot come before it")
                .replace("%1%", &d.recipe.features[user].name)
                .replace("%2%", &d.recipe.features[used].name);
            let text = self.tr("Edit rejected: %s").replace("%s", &reason);
            self.design.fail(text);
            return Ok(());
        }
        self.editor.keep_design(&next)?;
        self.design.row = Some(j);
        self.design.view.stamp += 1;
        Ok(())
    }

    pub(super) fn delete_body(&mut self, d: &Document) -> Result<(), String> {
        let Some(i) = self.design.body_row.and_then(|b| d.body_features().get(b).copied()) else {
            return Ok(());
        };
        self.design.body_row = None;
        self.design.row = Some(i);
        self.delete_feature(d)
    }

    fn bodies_card(&mut self, ui: &mut Ui, d: &Document, bodies: &[Body]) -> Result<(), String> {
        let title = self.tr("Bodies");
        self.design.body_visible.resize(bodies.len(), true);
        let makers = d.body_features();
        let mut delete = false;
        self.card(ui, "design_extrude", title, |app, ui| {
            Self::list(ui, |ui| {
                for i in 0..bodies.len() {
                    ui.horizontal(|ui| {
                        ui.set_min_height(27.);
                        let mut name = app.tr("Body %d").replace("%d", &(i + 1).to_string());
                        if let Some(f) = makers.get(i).and_then(|&m| d.recipe.features.get(m)) {
                            name = format!("{name} — {}", f.name);
                        }
                        if ui.selectable_label(app.design.body_row == Some(i), name).clicked() {
                            app.design.body_row = Some(i);
                            app.design.row = None;
                            app.design.solid = pick::Solid::Body(i);
                            app.design.view.stamp += 1;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if app.design_button(ui, "design_delete", 20., 15., true, "Delete Body") {
                                app.design.body_row = Some(i);
                                delete = true;
                            }
                            let shown = app.design.body_visible[i];
                            let (icon, tip) = if shown { ("design_eye", "Hide") } else { ("design_eye_off", "Show") };
                            if app.design_button(ui, icon, 20., 15., true, tip) {
                                app.design.body_visible[i] = !shown;
                                app.design.view.stamp += 1;
                            }
                        });
                    });
                }
            });
            Ok(())
        })?;
        if delete {
            self.delete_body(d)?;
        }
        Ok(())
    }

    fn variables_card(&mut self, ui: &mut Ui, d: &Document) -> Result<(), String> {
        let title = self.tr("Variables");
        let picked_id = Id::new("design_variable");
        let picked: Option<String> = ui.data(|m| m.get_temp(picked_id)).filter(|n| d.recipe.variables.contains_key(n));
        let mut remove = false;
        self.card_with(
            ui,
            "design_constrain",
            title,
            |app, ui| {
                if app.design_button(ui, "design_delete", 26., 15., picked.is_some(), "Delete variable") {
                    remove = true;
                }
                if app.design_button(ui, "design_edit", 26., 15., picked.is_some(), "Edit variable")
                    && let Some(name) = &picked
                {
                    let expression = d.recipe.variables.get(name).cloned().unwrap_or_default();
                    app.design.variable = Some(Variable { old: Some(name.clone()), name: name.clone(), expression });
                }
                if app.design_button(ui, "add", 26., 18., true, "Add variable") {
                    app.design.variable = Some(Variable { old: None, name: String::new(), expression: String::new() });
                }
                Ok(())
            },
            |app, ui| {
                Self::list(ui, |ui| {
                    Grid::new("variables").num_columns(2).min_col_width(80.).striped(true).show(ui, |ui| {
                        ui.label(app.tr("Name"));
                        ui.label(app.tr("Expression"));
                        ui.end_row();
                        for (name, expression) in &d.recipe.variables {
                            if ui.selectable_label(picked.as_ref() == Some(name), name).clicked() {
                                ui.data_mut(|m| m.insert_temp(picked_id, name.clone()));
                            }
                            ui.label(expression);
                            ui.end_row();
                        }
                    });
                    ui.add_space(8.);
                });
                Ok(())
            },
        )?;
        if remove && let Some(name) = picked {
            let mut next = d.clone();
            next.recipe.variables.remove(&name);
            self.commit_variables(&next)?;
        }
        Ok(())
    }

    fn commit_variables(&mut self, next: &Document) -> Result<(), String> {
        next.recipe.evaluated()?;
        self.editor.keep_design(next)?;
        self.design.view.stamp += 1;
        Ok(())
    }

    /// Opens the name of the picked feature, or of the one that makes the picked body.
    pub(super) fn start_rename(&mut self, d: &Document) {
        let body = self.design.body_row.or_else(|| self.design.solid.body());
        let row = self.design.row.or_else(|| body.and_then(|b| d.body_features().get(b).copied()));
        match row.and_then(|i| Some((i, d.recipe.features.get(i)?.name.clone()))) {
            Some(open) => self.design.renaming = Some(open),
            None => {
                let text = self.tr("Select a feature, or a body, first — then rename it");
                self.design.say(text);
            }
        }
    }

    pub(super) fn rename(&mut self, d: &Document, row: usize, name: &str) -> Result<(), String> {
        let mut next = d.clone();
        let Some(f) = next.recipe.features.get_mut(row) else { return Ok(()) };
        f.name = name.to_owned();
        self.editor.keep_design(&next)?;
        self.design.view.stamp += 1;
        Ok(())
    }

    pub(super) fn rename_dialog(&mut self, ctx: &Context, d: &Document) -> Result<(), String> {
        let Some((row, mut name)) = self.design.renaming.take() else { return Ok(()) };
        let (mut ok, mut cancel) = (false, false);
        let shown = crate::controls::Modal::new(Id::new("design_rename_dialog")).show(ctx, |ui| {
            crate::controls::title(ui, self.tr("Rename"));
            let field = crate::controls::field(ui, &mut name, 260.);
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if !field.has_focus() && !field.lost_focus() {
                field.request_focus();
            }
            crate::controls::answers(ui, |ui| {
                ok = crate::controls::main(ui, !name.trim().is_empty(), self.tr("OK")).clicked() || entered;
                cancel = crate::controls::other(ui, true, self.tr("Cancel")).clicked();
            });
        });
        if ok && !name.trim().is_empty() {
            self.rename(d, row, name.trim())?;
        } else if !cancel && !shown.should_close() {
            self.design.renaming = Some((row, name));
        }
        Ok(())
    }

    pub(super) fn variable_dialog(&mut self, ctx: &Context, d: &Document) -> Result<(), String> {
        let Some(mut v) = self.design.variable.take() else { return Ok(()) };
        let title = self.tr(if v.old.is_some() { "Edit variable" } else { "Add variable" });
        let (mut ok, mut cancel) = (false, false);
        let shown = crate::controls::Modal::new(Id::new("design_variable_dialog")).show(ctx, |ui| {
            crate::controls::title(ui, &title);
            Grid::new("variable").num_columns(2).spacing([10., 8.]).show(ui, |ui| {
                ui.label(self.tr("Name"));
                crate::controls::field(ui, &mut v.name, 220.);
                ui.end_row();
                ui.label(self.tr("Expression"));
                crate::controls::field(ui, &mut v.expression, 220.);
                ui.end_row();
            });
            crate::controls::answers(ui, |ui| {
                let ready = !v.name.trim().is_empty() && !v.expression.trim().is_empty();
                ok = crate::controls::main(ui, ready, self.tr("OK")).clicked();
                cancel = crate::controls::other(ui, true, self.tr("Cancel")).clicked();
            });
        });
        if ok {
            let mut next = d.clone();
            if let Some(old) = &v.old {
                next.recipe.variables.remove(old);
            }
            next.recipe.variables.insert(v.name.trim().to_owned(), v.expression.trim().to_owned());
            if let Err(e) = self.commit_variables(&next) {
                let text = self.tr(&e);
                self.design.fail(text);
                self.design.variable = Some(v);
            }
        } else if !cancel && !shown.should_close() {
            self.design.variable = Some(v);
        }
        Ok(())
    }
}

fn d_plane(plane: &SketchPlane) -> &'static str {
    let n = plane.normal.map(f64::abs);
    if n[2] > 0.999 {
        "XY"
    } else if n[1] > 0.999 {
        "XZ"
    } else {
        "YZ"
    }
}

fn bar_separator(ui: &mut Ui) {
    ui.add_space(5.);
    let (rect, _) = ui.allocate_exact_size(vec2(1., 22.), Sense::hover());
    ui.painter().rect_filled(rect, 0., look::Look::of(ui).line);
    ui.add_space(5.);
}

/// The fields of a feature that name another feature by its place.
fn references(f: &mut Feature) -> impl Iterator<Item = &mut i32> {
    [
        &mut f.sketch_ref,
        &mut f.sweep_path_ref,
        &mut f.rib_sketch_ref,
        &mut f.pattern_curve_sketch,
        &mut f.mate_cs_a,
        &mut f.mate_cs_b,
    ]
    .into_iter()
    .chain(f.loft_profile_refs.iter_mut())
}

/// Takes a feature out; what used it has no source then.
pub(super) fn remove_feature(d: &mut Document, i: usize) {
    d.recipe.features.remove(i);
    for f in &mut d.recipe.features {
        for r in references(f) {
            if *r == i as i32 {
                *r = -1;
            } else if *r > i as i32 {
                *r -= 1;
            }
        }
    }
}

/// Exchanges neighbours, when neither uses the other.
pub(super) fn swap_features(d: &mut Document, i: usize, j: usize) -> bool {
    let (low, high) = (i.min(j), i.max(j));
    if references(&mut d.recipe.features[high]).any(|r| *r == low as i32) {
        return false;
    }
    d.recipe.features.swap(low, high);
    for f in &mut d.recipe.features {
        for r in references(f) {
            if *r == low as i32 {
                *r = high as i32;
            } else if *r == high as i32 {
                *r = low as i32;
            }
        }
    }
    true
}

/// The picture that the Constrain toolbar has for a kind of constraint.
fn constraint_icon(kind: Constraint) -> &'static str {
    match kind {
        Constraint::Fix => "design_c_fix",
        Constraint::Coincident | Constraint::PointOnLine | Constraint::PointOnObject => "design_c_coincident",
        Constraint::Horizontal => "design_c_horizontal",
        Constraint::Vertical => "design_c_vertical",
        Constraint::Distance => "design_dimension",
        Constraint::EqualLength => "design_c_equal",
        Constraint::Parallel => "design_c_parallel",
        Constraint::Perpendicular => "design_c_perpendicular",
        Constraint::Concentric => "design_c_concentric",
        Constraint::Tangent => "design_c_tangent",
        Constraint::Midpoint => "design_c_midpoint",
        Constraint::Angle => "design_c_angle",
        Constraint::Radius => "design_c_radius",
        Constraint::Diameter => "design_c_diameter",
        _ => "design_constrain",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_keep_their_sketch_when_the_tree_changes() {
        let sketch = |name: &str| Feature { name: name.into(), ..Default::default() };
        let mut d = Document::default();
        d.recipe.features =
            vec![sketch("a"), sketch("b"), Feature { kind: Kind::Extrude, sketch_ref: 1, ..Default::default() }];
        assert!(!swap_features(&mut d, 2, 1));
        assert!(swap_features(&mut d, 0, 1));
        assert_eq!((d.recipe.features[0].name.as_str(), d.recipe.features[2].sketch_ref), ("b", 0));
        remove_feature(&mut d, 1);
        assert_eq!(d.recipe.features[1].sketch_ref, 0);
        remove_feature(&mut d, 0);
        assert_eq!(d.recipe.features[0].sketch_ref, -1);
    }
}
