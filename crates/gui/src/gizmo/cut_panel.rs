//! `GLGizmoCut3D::render_cut_plane_input_window` and `render_connectors_input_window`.
use super::*;
use crate::controls::{ComboBox, Tip, radio_value, row_value, tick};
use crate::look::Look;
use crate::panel;

const ORANGE: Color32 = Color32::from_rgb(255, 111, 0);
const SHAPES: [&str; 4] = ["Triangle", "Square", "Hexagon", "Circle"];
/// The width of the column of names.
const NAMES: f32 = 130.;
const MM_PER_INCH: f64 = 25.4;

fn named(ui: &mut Ui, name: String) {
    let (rect, _) = ui.allocate_exact_size(vec2(NAMES, 24.), Sense::hover());
    let font = FontId::proportional(panel::TEXT);
    let ink = if ui.is_enabled() { Look::of(ui).text } else { Look::of(ui).soft };
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, name, font, ink);
}

/// A row with a value and its tolerance, each with a slider.
fn pair(ui: &mut Ui, name: String, hint: String, [value, tolerance]: [&mut f32; 2], size: f32) {
    ui.horizontal(|ui| pair_in(ui, name, hint, [value, tolerance], size));
}

fn pair_in(ui: &mut Ui, name: String, hint: String, [value, tolerance]: [&mut f32; 2], size: f32) {
    named(ui, name);
    panel::gauge(ui, value, 1.0..=size.max(1.1), 2, [60., 76.], " mm");
    ui.scope(|ui| {
        panel::gauge(ui, tolerance, 0.0..=0.5 * size.max(1.1), 2, [60., 76.], " mm");
    })
    .response
    .tip(hint);
}

fn degrees(ui: &mut Ui, name: String, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> bool {
    ui.horizontal(|ui| {
        named(ui, name);
        panel::gauge(ui, value, range, 0, [60., 76.], "°")
    })
    .inner
}

/// The hexagon in the colour of a part.
fn marker(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
    let points = (0..6).map(|i| {
        let a = std::f32::consts::TAU * i as f32 / 6.;
        rect.center() + 9. * vec2(a.cos(), a.sin())
    });
    ui.painter().add(Shape::convex_polygon(points.collect(), color, Stroke::NONE));
}

impl App {
    /// The panel of the cut. `true` to cut, `false` to close.
    pub(super) fn cut_panel(&mut self, ctx: &Context, canvas: Rect, g: &mut Gizmo) -> Option<bool> {
        let o = &self.editor.scene.model.objects[g.selected];
        let bounds = o.raw_bounding_box()?;
        let invalid = g.joinery.invalid(o, g.cut_plane());
        let crosses = g.intersects(o);
        let offset = o.instances[0].transform.offset();
        let anchor = self.tool_anchor(canvas);
        let mut answer = None;
        panel::show(ctx, "cut_panel", anchor, canvas, |ui| {
            if g.joinery.editing {
                self.connector_controls(ui, g, bounds.size());
            } else {
                answer = self.plane_controls(ui, g, &bounds, offset, crosses && invalid_free(&invalid));
            }
            self.cut_warnings(ui, g, &invalid, crosses);
        });
        answer
    }

    fn plane_controls(
        &mut self,
        ui: &mut Ui,
        g: &mut Gizmo,
        bounds: &orca_geometry::BoundingBoxf3,
        offset: [f64; 3],
        sound: bool,
    ) -> Option<bool> {
        let connected = !g.joinery.placed.is_empty();
        let inches = self.desktop.flag("use_inches");
        let per_unit = if inches { MM_PER_INCH } else { 1. };
        let unit = if inches { self.cat.context("inches", "in").to_owned() } else { self.tr("mm") };
        ui.add_enabled_ui(!connected, |ui| {
            ui.horizontal(|ui| {
                named(ui, self.tr("Mode"));
                let names = [self.tr("Planar"), self.tr("Dovetail")];
                let now = usize::from(g.joinery.mode == Joint::Groove);
                ComboBox::from_id_salt("cut_mode").width(170.).selected_text(&names[now]).show_ui(ui, |ui| {
                    for (mode, name) in [Joint::Plane, Joint::Groove].into_iter().zip(&names) {
                        if row_value(ui, &mut g.joinery.mode, mode, name).changed() {
                            g.parts = None;
                        }
                    }
                });
            });
        });
        let inverse = g.cut_plane().inverse();
        let mut low = [f64::MAX; 3];
        let mut high = [f64::MIN; 3];
        for i in 0..8 {
            let corner = std::array::from_fn(|j| if i & (1 << j) == 0 { bounds.min[j] } else { bounds.max[j] });
            let p = inverse.transform_point(corner);
            for k in 0..3 {
                low[k] = low[k].min(p[k]);
                high[k] = high[k].max(p[k]);
            }
        }
        ui.horizontal(|ui| {
            named(ui, self.tr("Size"));
            let size: [f64; 3] = std::array::from_fn(|k| (high[k] - low[k]) / per_unit);
            ui.label(format!("{:.2} x {:.2} x {:.2} {unit}", size[0], size[1], size[2]));
        });
        let initial = g.angles == [0.; 3] && g.center == bounds.center();
        ui.horizontal(|ui| {
            named(ui, self.tr("Cut position"));
            ui.label("Z:");
            let mut z = (g.center[2] + offset[2]) / per_unit;
            let field = DragValue::new(&mut z).speed(0.).fixed_decimals(2).update_while_editing(false);
            if ui.add_sized([60., 24.], field).changed() {
                g.center[2] = z * per_unit - offset[2];
                g.parts = None;
            }
            let icon = self.icon("toolbar_reset:white");
            if let Some(image) = icon {
                let button = Button::image(image.fit_to_exact_size(Vec2::splat(16.)).tint(Color32::GRAY)).frame(false);
                let hint = self.tr("Reset cutting plane");
                if ui.add_enabled(!initial, button).tip(hint).clicked() {
                    g.reset_plane(bounds.center());
                }
            }
        });
        if g.joinery.mode == Joint::Plane {
            panel::separator(ui);
            let one_side = !g.cut.upper.keep || !g.cut.lower.keep || g.cut.as_parts;
            let name = self.tr(if connected { "Edit connectors" } else { "Add connectors" });
            if ui.add_enabled(!one_side, Button::new(name)).clicked() {
                g.joinery.editing = true;
                g.parts = None;
            }
        } else {
            self.groove_controls(ui, g, bounds.size());
        }
        panel::separator(ui);
        self.after_cut(ui, g);
        panel::separator(ui);
        let width = ui.min_rect().width();
        let rows = vec![
            (self.tr("Drag"), self.tr("Move cut line")),
            (format!("Shift+{}", self.tr("Drag")), self.tr("Draw cut line")),
        ];
        let keeps =
            if g.cut.as_parts { g.cut.upper.keep && g.cut.lower.keep } else { g.cut.upper.keep || g.cut.lower.keep };
        let fits = g.joinery.mode != Joint::Groove
            || connectors::groove_fits(&self.editor.scene.model.objects[g.selected], g.cut_plane(), g.joinery.groove);
        let ready = sound && fits && keeps && g.parts.as_ref().is_none_or(|p| p.both_sides());
        let icon = self.icon("toolbar_tooltip");
        let mut answer = None;
        ui.horizontal(|ui| {
            panel::help(ui, icon, &rows);
            if g.joinery.mode == Joint::Plane {
                let changed = !initial || connected || g.parts.is_some();
                let hint = self.tr("Reset the cutting plane, remove connectors, and clear part assignments.");
                if ui.add_enabled(changed, Button::new(self.tr("Reset"))).tip(hint).clicked() {
                    g.reset_plane(bounds.center());
                    g.joinery.placed.clear();
                }
            }
            panel::right(ui, width, |ui| {
                if ui.button(self.tr("Cancel")).clicked() {
                    answer = Some(false);
                }
                if panel::primary(ui, self.tr("Perform cut"), ready).clicked() {
                    answer = Some(true);
                }
            });
        });
        answer
    }

    fn groove_controls(&mut self, ui: &mut Ui, g: &mut Gizmo, size: [f64; 3]) {
        panel::separator(ui);
        let mean = (size.iter().sum::<f64>() / 9.) as f32;
        let hint = self.tr("Tolerance");
        let back = self.tr("Reset");
        let icon = self.icon("toolbar_reset:white");
        let reset = |ui: &mut Ui, changed: bool| {
            let Some(image) = icon.clone() else { return false };
            let button = Button::image(image.fit_to_exact_size(Vec2::splat(16.)).tint(Color32::GRAY)).frame(false);
            ui.add_enabled(changed, button).tip(back.clone()).clicked()
        };
        let start = g.joinery.groove_start;
        let groove = &mut g.joinery.groove;
        ui.colored_label(ORANGE, format!("{}: ", self.tr("Groove")));
        for (name, value, tolerance, first, size) in [
            ("Depth", &mut groove.depth, &mut groove.depth_tolerance, start.depth, mean.max(10.)),
            ("Width", &mut groove.width, &mut groove.width_tolerance, start.width, (4. * mean).max(40.)),
        ] {
            ui.horizontal(|ui| {
                pair_in(ui, self.tr(name), hint.clone(), [&mut *value, &mut *tolerance], size);
                if reset(ui, *value != first || *tolerance != 0.1) {
                    (*value, *tolerance) = (first, 0.1);
                }
            });
        }
        for (name, value, first, range) in [
            ("Flap Angle", &mut groove.flap_angle, start.flap_angle, FLAP),
            ("Groove Angle", &mut groove.angle, start.angle, ANGLE),
        ] {
            ui.horizontal(|ui| {
                named(ui, self.tr(name));
                let mut shown = value.to_degrees();
                if panel::gauge(ui, &mut shown, range, 0, [60., 76.], "°") {
                    *value = shown.to_radians();
                }
                if reset(ui, *value != first) {
                    *value = first;
                }
            });
        }
        ui.colored_label(ORANGE, format!("{}: ", self.tr("Multiple")));
        ui.horizontal(|ui| {
            named(ui, self.tr("Count"));
            let mut count = groove.count as f32;
            if panel::gauge(ui, &mut count, 1.0..=*COUNT.end() as f32, 0, [60., 76.], "") {
                groove.count = count.round() as usize;
            }
            if reset(ui, groove.count != start.count) {
                groove.count = start.count;
            }
        });
        ui.add_enabled_ui(groove.count > 1, |ui| {
            ui.horizontal(|ui| {
                named(ui, self.tr("Gap"));
                panel::gauge(ui, &mut groove.gap, 1.0..=100., 2, [60., 76.], " mm");
                if reset(ui, groove.gap != start.gap) {
                    groove.gap = start.gap;
                }
            });
        });
        ui.add_enabled_ui(false, |ui| {
            ui.horizontal(|ui| {
                named(ui, self.tr("Spacing"));
                ui.label(format!("{:.2}mm", groove.gap + groove.width));
            });
        });
    }

    fn after_cut(&mut self, ui: &mut Ui, g: &mut Gizmo) {
        let connected = !g.joinery.placed.is_empty();
        ui.label(format!("{}: ", self.tr("After cut")));
        let as_parts = g.cut.as_parts;
        for (name, color, side) in [
            ("Upper part", Color32::from_rgb(0, 255, 255), &mut g.cut.upper),
            ("Lower part", Color32::from_rgb(255, 0, 255), &mut g.cut.lower),
        ] {
            ui.horizontal(|ui| {
                marker(ui, color);
                let label = self.tr(name);
                ui.allocate_ui_with_layout(vec2(NAMES - 28., 24.), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_min_width(NAMES - 28.);
                    ui.label(label);
                });
                let mut kept = side.keep || connected;
                ui.add_enabled_ui(!connected && !as_parts, |ui| {
                    if tick(ui, &mut kept, self.tr("Keep")).changed() {
                        side.keep = kept;
                    }
                });
                ui.add_enabled_ui(side.keep && !as_parts, |ui| {
                    if tick(ui, &mut side.place, self.tr("Place on cut")).changed() {
                        side.flip = false;
                    }
                    if tick(ui, &mut side.flip, self.tr("Flip")).changed() {
                        side.place = false;
                    }
                });
            });
        }
        let fixed = connected || g.parts.is_some() || g.joinery.mode == Joint::Groove;
        ui.add_enabled_ui(!fixed, |ui| {
            if tick(ui, &mut g.cut.as_parts, self.tr("Cut to parts")).changed() && g.cut.as_parts {
                g.cut.upper = CutSide { keep: true, place: false, flip: false };
                g.cut.lower = g.cut.upper;
            }
        });
    }

    fn connector_controls(&mut self, ui: &mut Ui, g: &mut Gizmo, size: [f64; 3]) {
        ui.horizontal(|ui| {
            ui.colored_label(ORANGE, self.tr("Connectors"));
            let icon = self.icon("toolbar_reset:white");
            if let Some(image) = icon {
                let button = Button::image(image.fit_to_exact_size(Vec2::splat(16.)).tint(Color32::GRAY)).frame(false);
                let hint = self.tr("Remove connectors");
                if ui.add_enabled(!g.joinery.placed.is_empty(), button).tip(hint).clicked() {
                    g.joinery.placed.clear();
                }
            }
            if ui.add_enabled(!g.joinery.placed.is_empty(), Button::new(self.tr("Flip cut plane"))).clicked() {
                g.flip_plane();
            }
        });
        let j = &mut g.joinery;
        let before = j.kind;
        let settings = j.settings();
        ui.horizontal(|ui| {
            named(ui, self.tr("Type"));
            for (kind, name) in
                [(ConnectorKind::Plug, "Plug"), (ConnectorKind::Dowel, "Dowel"), (ConnectorKind::Snap, "Snap")]
            {
                radio_value(ui, &mut j.kind, kind, self.tr(name));
            }
        });
        if j.kind != before {
            match j.kind {
                ConnectorKind::Dowel => j.tapered = false,
                ConnectorKind::Snap => j.shape = 3,
                ConnectorKind::Plug => (),
            }
        }
        ui.add_enabled_ui(j.kind == ConnectorKind::Plug, |ui| {
            ui.horizontal(|ui| {
                named(ui, self.tr("Style"));
                let names = [self.tr("Prism"), self.tr("Frustum")];
                let now = &names[usize::from(j.tapered)];
                ComboBox::from_id_salt("cut_style").width(170.).selected_text(now).show_ui(ui, |ui| {
                    for (tapered, name) in [false, true].into_iter().zip(&names) {
                        row_value(ui, &mut j.tapered, tapered, name);
                    }
                });
            });
        });
        ui.add_enabled_ui(j.kind != ConnectorKind::Snap, |ui| {
            ui.horizontal(|ui| {
                named(ui, self.tr("Shape"));
                let names = SHAPES.map(|n| self.tr(n));
                ComboBox::from_id_salt("cut_shape").width(170.).selected_text(&names[j.shape]).show_ui(ui, |ui| {
                    for (i, name) in names.iter().enumerate() {
                        row_value(ui, &mut j.shape, i, name);
                    }
                });
            });
        });
        let mean = (size.iter().sum::<f64>() / 9.) as f32;
        let hint = self.tr("Tolerance");
        let depth = [&mut j.height, &mut j.tolerance];
        pair(ui, self.tr("Depth"), hint.clone(), depth, mean.max(10.));
        // The slider is for the diameter.
        let mut width = [2. * j.radius, 2. * j.radial];
        let [diameter, loose] = &mut width;
        pair(ui, self.tr("Size"), hint, [diameter, loose], mean.max(10.));
        [j.radius, j.radial] = width.map(|v| 0.5 * v);
        let mut angle = j.angle.to_degrees();
        if degrees(ui, self.tr("Rotation"), &mut angle, 0.0..=180.) {
            j.angle = angle.to_radians();
        }
        if j.kind == ConnectorKind::Snap {
            let icon = self.icon("toolbar_reset:white");
            let top = 100. * j.snap_space;
            for (name, hint, value, first, range) in [
                ("Bulge", "Bulge proportion related to radius", &mut j.snap_bulge, 0.15, 5.0..=top),
                ("Space", "Space proportion related to radius", &mut j.snap_space, 0.3, 10.0..=50.),
            ] {
                ui.horizontal(|ui| {
                    named(ui, self.tr(name));
                    let mut percent = 100. * *value;
                    ui.scope(|ui| {
                        if panel::gauge(ui, &mut percent, range, 0, [60., 76.], " %") {
                            *value = 0.01 * percent;
                        }
                    })
                    .response
                    .tip(self.tr(hint));
                    if let Some(image) = icon.clone() {
                        let image = image.fit_to_exact_size(Vec2::splat(16.)).tint(Color32::GRAY);
                        let button = Button::image(image).frame(false);
                        if ui.add_enabled(*value != first, button).tip(self.tr("Reset")).clicked() {
                            *value = first;
                        }
                    }
                });
            }
        }
        j.apply_changes(settings);
        panel::separator(ui);
        let rows = vec![
            (self.tr("Left mouse button"), self.tr("Add connector")),
            (self.tr("Right mouse button"), self.tr("Remove connector")),
            (self.tr("Drag"), self.tr("Move connector")),
            (format!("Shift+{}", self.tr("Left mouse button")), self.tr("Add connector to selection")),
            (format!("Alt+{}", self.tr("Left mouse button")), self.tr("Remove connector from selection")),
            ("Ctrl+A".to_owned(), self.tr("Select all connectors")),
        ];
        let width = ui.min_rect().width();
        let icon = self.icon("toolbar_tooltip");
        ui.horizontal(|ui| {
            panel::help(ui, icon, &rows);
            panel::right(ui, width, |ui| {
                if ui.button(self.tr("Cancel")).clicked() {
                    g.joinery.placed.clear();
                    g.joinery.editing = false;
                }
                if panel::primary(ui, self.tr("Confirm connectors"), true).clicked() {
                    g.joinery.selected.fill(false);
                    g.joinery.editing = false;
                }
            });
        });
    }

    /// `render_input_window_warning`.
    fn cut_warnings(&mut self, ui: &mut Ui, g: &Gizmo, invalid: &connectors::Invalid, crosses: bool) {
        let mut texts = vec![];
        let warning = self.tr("Warning");
        if !invalid_free(invalid) {
            let mut out = format!("{warning}: {}:", self.tr("Invalid connectors detected"));
            for (list, one, many) in [
                (
                    &invalid.outside_contour,
                    "%1$d connector is out of cut contour",
                    "%1$d connectors are out of cut contour",
                ),
                (&invalid.outside_object, "%1$d connector is out of object", "%1$d connectors are out of object"),
            ] {
                if !list.is_empty() {
                    let line = self.cat.plural(one, many, list.len() as u32).replace("%1$d", &list.len().to_string());
                    out += &format!("\n - {line}");
                }
            }
            if invalid.overlap {
                out += &format!("\n - {}", self.tr("Some connectors are overlapped"));
            }
            texts.push(out);
        }
        if !g.cut.upper.keep && !g.cut.lower.keep {
            texts.push(format!("{warning}: {}", self.tr("Select at least one object to keep after cutting.")));
        }
        if !crosses {
            texts.push(format!("{warning}: {}", self.tr("Cut plane is placed out of object")));
        } else if g.joinery.mode == Joint::Groove
            && !connectors::groove_fits(&self.editor.scene.model.objects[g.selected], g.cut_plane(), g.joinery.groove)
        {
            texts.push(format!("{warning}: {}", self.tr("Cut plane with groove is invalid")));
        }
        if texts.is_empty() {
            return;
        }
        panel::separator(ui);
        ui.set_max_width(ui.min_rect().width());
        let colour = ui.visuals().warn_fg_color;
        for text in texts {
            ui.add(Label::new(RichText::new(text).color(colour)).wrap());
        }
    }
}

fn invalid_free(invalid: &connectors::Invalid) -> bool {
    invalid.outside_contour.is_empty() && invalid.outside_object.is_empty() && !invalid.overlap
}
