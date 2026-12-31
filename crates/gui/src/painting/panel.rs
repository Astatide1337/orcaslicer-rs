//! The panels of the four painting tools: GLGizmoFdmSupports.cpp, GLGizmoSeam.cpp,
//! GLGizmoFuzzySkin.cpp and GLGizmoMmuSegmentation.cpp.
use super::Brush;
use crate::{App, controls::Tip, look, look::TEAL, panel};
use eframe::egui::*;
use orca_config::{Value, enums::FuzzySkinType};
use orca_edit::{PaintChannel, PaintStroke, PaintTool};

const RADIUS: std::ops::RangeInclusive<f32> = 0.4..=8.;
/// The colour tool takes a finer brush.
const COLOUR_RADIUS: std::ops::RangeInclusive<f32> = 0.1..=8.;
const HEIGHT: std::ops::RangeInclusive<f32> = 0.1..=8.;
const ANGLE: std::ops::RangeInclusive<f32> = 0.0..=90.;
const GAP: std::ops::RangeInclusive<f32> = 0.0..=5.;

/// The buttons under "Tool type": the brush, its picture and its name.
fn tools(channel: PaintChannel) -> &'static [(&'static str, &'static str, &'static str)] {
    const CIRCLE: (&str, &str, &str) = ("paint_tool_circle", "circle_paint", "Circle");
    const SPHERE: (&str, &str, &str) = ("paint_tool_sphere", "toolbar_modifier_sphere", "Sphere");
    const TRIANGLE: (&str, &str, &str) = ("paint_tool_triangle", "triangle_paint", "Triangle");
    const HEIGHT_RANGE: (&str, &str, &str) = ("paint_tool_height_range", "height_range", "Height Range");
    const SMART: (&str, &str, &str) = ("smart_fill", "fill_paint", "Fill");
    const BUCKET: (&str, &str, &str) = ("paint_tool_fill", "fill_paint", "Fill");
    const GAPS: (&str, &str, &str) = ("paint_tool_gap_fill", "gap_fill", "Gap Fill");
    match channel {
        PaintChannel::Support => &[CIRCLE, SPHERE, SMART, GAPS],
        PaintChannel::Seam => &[CIRCLE, SPHERE],
        PaintChannel::FuzzySkin => &[CIRCLE, SPHERE, TRIANGLE, SMART],
        PaintChannel::Colour => &[CIRCLE, SPHERE, TRIANGLE, HEIGHT_RANGE, BUCKET, GAPS],
    }
}

/// What the keys and the pointer do with a tool.
fn shortcuts(channel: PaintChannel, kind: &str) -> Vec<(&'static str, &'static str)> {
    const LEFT: &str = "Left mouse button";
    const SHIFT: &str = "Shift+Left mouse button";
    const WHEEL: &str = "Ctrl+Mouse wheel";
    let size = match kind {
        "paint_tool_fill" | "smart_fill" => Some("Smart fill angle"),
        "paint_tool_gap_fill" => Some("Gap area"),
        "paint_tool_triangle" => None,
        "paint_tool_height_range" => Some("Height range"),
        _ => Some("Brush size"),
    };
    let gaps = kind == "paint_tool_gap_fill";
    let mut rows = match channel {
        _ if gaps => vec![],
        PaintChannel::Support => {
            vec![(LEFT, "Enforce supports"), ("Right mouse button", "Block supports"), (SHIFT, "Erase")]
        }
        PaintChannel::Seam => vec![(LEFT, "Enforce seam"), ("Right mouse button", "Block seam"), (SHIFT, "Erase")],
        PaintChannel::FuzzySkin => vec![(LEFT, "Add fuzzy skin"), (SHIFT, "Remove fuzzy skin")],
        PaintChannel::Colour => vec![(LEFT, "Paint"), (SHIFT, "Erase")],
    };
    rows.extend(size.map(|s| (WHEEL, s)));
    if channel == PaintChannel::Colour {
        rows.push(("Alt+Shift+Enter", "Toggle Wireframe"));
    }
    rows
}

impl Brush {
    /// Ctrl and the wheel: the size of what the tool does.
    pub(crate) fn wheel(&mut self, up: bool) {
        let step = if up { 1. } else { -1. };
        let turn = |v: &mut f32, by: f32, range: std::ops::RangeInclusive<f32>| {
            *v = (*v + step * by).clamp(*range.start(), *range.end());
        };
        match self.kind {
            "paint_tool_height_range" => turn(&mut self.height, 0.2, HEIGHT),
            "paint_tool_circle" | "paint_tool_sphere" => {
                let range = self.radius_range();
                turn(&mut self.radius, 0.2, range);
            }
            "paint_tool_fill" | "smart_fill" => turn(&mut self.angle, 1., ANGLE),
            "paint_tool_gap_fill" => turn(&mut self.gap, 0.2, GAP),
            _ => (),
        }
    }
    fn radius_range(&self) -> std::ops::RangeInclusive<f32> {
        if self.channel == Some(PaintChannel::Colour) { COLOUR_RADIUS } else { RADIUS }
    }
}

impl App {
    /// The filament colours, one for each filament.
    fn filament_palette(&self) -> Vec<Color32> {
        let Some(bundle) = &self.settings.bundle else { return vec![] };
        let colours = bundle.project_config.strings("filament_colour").unwrap_or_default();
        (0..bundle.filament_names.len().min(32))
            .map(|i| {
                let [r, g, b, _] = colours.get(i).map_or([128; 4], |c| orca_config::flush::parse_color4(c));
                Color32::from_rgb(r, g, b)
            })
            .collect()
    }

    /// Draws the panel of the open painting tool.
    pub(crate) fn paint_panel(&mut self, ctx: &Context, canvas: Rect) {
        let Some(mut brush) = self.prepare.brush.take() else { return };
        let Some(channel) = brush.channel else {
            self.prepare.brush = Some(brush);
            return;
        };
        let Some(&object) = self.editor.scene.selected.first().filter(|_| self.editor.scene.selected.len() == 1) else {
            return;
        };
        if ctx.input(|i| i.key_pressed(Key::Escape)) && !ctx.wants_keyboard_input() {
            return;
        }
        if !tools(channel).iter().any(|t| t.0 == brush.kind) {
            // The keys name one fill for every tool.
            let fill = matches!(brush.kind, "paint_tool_fill" | "smart_fill");
            let same = tools(channel).iter().find(|t| fill && t.2 == "Fill");
            brush.kind = same.map_or("paint_tool_circle", |t| t.0);
        }
        let palette = self.filament_palette();
        if channel == PaintChannel::Colour && !ctx.wants_keyboard_input() {
            const DIGITS: [Key; 10] = [
                Key::Num0,
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
            ];
            let (typed, now) = ctx.input(|input| {
                let typed = (0..10u8).find(|&d| input.modifiers.is_none() && input.key_pressed(DIGITS[d as usize]));
                (typed, input.time)
            });
            if let Some(n) = number_key(&mut brush.tens, typed, now).filter(|&n| usize::from(n) <= palette.len()) {
                brush.state = n;
            }
            if brush.tens.is_some() {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        let anchor = self.tool_anchor(canvas);
        let mut done = false;
        panel::show(ctx, "paint_panel", anchor, canvas, |ui| {
            if channel == PaintChannel::Colour {
                self.filament_buttons(ui, &mut brush, object, &palette);
            }
            self.tool_buttons(ui, &mut brush, channel);
            self.tool_values(ui, &mut brush, object, channel);
            panel::separator(ui);
            done = self.paint_footer(ui, &brush, object, channel);
            if channel == PaintChannel::FuzzySkin {
                self.fuzzy_warning(ui, object);
            }
        });
        if !done {
            self.prepare.brush = Some(brush);
        }
    }

    fn filament_buttons(&mut self, ui: &mut Ui, brush: &mut Brush, object: usize, palette: &[Color32]) {
        ui.label(self.tr("Filaments"));
        brush.state = brush.state.clamp(1, palette.len().max(1) as u8);
        ui.horizontal(|ui| {
            for (i, colour) in palette.iter().enumerate() {
                let slot = i as u8 + 1;
                let hint = self.tr("Shortcut Key %d").replace("%d", &slot.to_string());
                if swatch(ui, slot, *colour, brush.state == slot).tip(hint).clicked() {
                    brush.state = slot;
                }
            }
        });
        CollapsingHeader::new(self.tr("Remap filaments")).id_salt("remap").show(ui, |ui| {
            self.remap(ui, brush, object, palette);
        });
    }

    /// `render_filament_remap_ui`: which filament takes the place of each that the object uses.
    fn remap(&mut self, ui: &mut Ui, brush: &mut Brush, object: usize, palette: &[Color32]) {
        let o = &self.editor.scene.model.objects[object];
        let used = used_filaments(o);
        brush.remap.resize(palette.len(), 0);
        for (i, to) in brush.remap.iter_mut().enumerate() {
            if *to == 0 || *to > palette.len() as u8 {
                *to = i as u8 + 1;
            }
        }
        ui.horizontal(|ui| {
            for from in used.into_iter().filter(|&f| usize::from(f) <= palette.len()) {
                let i = usize::from(from) - 1;
                let to = brush.remap[i];
                let shown = palette[usize::from(to) - 1];
                let mut r = swatch(ui, from, shown, false);
                if to != from {
                    r = r.tip(format!("{from} >> {to}"));
                }
                Popup::menu(&r).show(|ui| {
                    ui.label(self.tr("To:"));
                    ui.horizontal(|ui| {
                        for (j, colour) in palette.iter().enumerate() {
                            let slot = j as u8 + 1;
                            if swatch(ui, slot, *colour, brush.remap[i] == slot).clicked() {
                                brush.remap[i] = slot;
                                ui.close();
                            }
                        }
                    });
                });
            }
        });
        let mapped = brush.remap.iter().enumerate().any(|(i, &to)| usize::from(to) != i + 1);
        ui.horizontal(|ui| {
            if ui.add_enabled(mapped, Button::new(self.tr("Remap"))).clicked() {
                let map = brush.remap.clone();
                let result = self.editor.edit(|s| {
                    remap_filaments(&mut s.model.objects[object], &map);
                    Ok::<_, String>(())
                });
                if let Err(e) = result {
                    self.message = e;
                }
                brush.remap.clear();
                self.view = None;
            }
            if ui.add_enabled(mapped, Button::new(self.tr("Reset"))).clicked() {
                brush.remap.clear();
            }
        });
    }

    fn tool_buttons(&mut self, ui: &mut Ui, brush: &mut Brush, channel: PaintChannel) {
        ui.label(self.tr("Tool type"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 20.;
            for &(kind, icon, name) in tools(channel) {
                let on = brush.kind == kind;
                let (rect, r) = ui.allocate_exact_size(Vec2::splat(26.), Sense::click());
                if on {
                    let fill = Color32::from_rgba_unmultiplied(0, 150, 136, 64);
                    ui.painter().rect(rect, 3., fill, Stroke::new(1., TEAL), StrokeKind::Inside);
                } else if r.hovered() {
                    ui.painter().rect_filled(rect, 3., Color32::from_rgba_unmultiplied(153, 153, 153, 51));
                }
                let dark = if self.dark { "_dark" } else { "" };
                if let Some(image) = self.icon(&format!("{icon}{dark}")).or_else(|| self.icon(icon)) {
                    image.paint_at(ui, rect.shrink(4.));
                }
                let name = self.tr(name);
                r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, &name));
                if r.tip(name).clicked() {
                    brush.kind = kind;
                }
            }
        });
    }

    fn tool_values(&mut self, ui: &mut Ui, brush: &mut Brush, object: usize, channel: PaintChannel) {
        let row = |ui: &mut Ui, name: String, value: &mut f32, range, decimals| {
            ui.horizontal(|ui| {
                let width = 130.;
                let (rect, _) = ui.allocate_exact_size(vec2(width, 24.), Sense::hover());
                let font = FontId::proportional(panel::TEXT);
                let ink = look::Look::of(ui).text;
                ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, name, font, ink);
                panel::slider(ui, value, range, decimals)
            })
            .inner
        };
        let range = brush.radius_range();
        match brush.kind {
            "paint_tool_circle" | "paint_tool_sphere" => {
                row(ui, self.tr("Brush size"), &mut brush.radius, range, 2);
            }
            "paint_tool_height_range" => {
                let name = format!("{}:", self.tr("Height range"));
                row(ui, name, &mut brush.height, HEIGHT, 2);
            }
            "smart_fill" => {
                row(ui, self.tr("Smart fill angle"), &mut brush.angle, ANGLE, 0);
            }
            "paint_tool_fill" if brush.edge_detection => {
                row(ui, self.tr("Smart fill angle"), &mut brush.angle, ANGLE, 0);
            }
            "paint_tool_gap_fill" => {
                let name = if channel == PaintChannel::Colour {
                    format!("{}:", self.tr("Gap area"))
                } else {
                    self.tr("Gap area")
                };
                row(ui, name, &mut brush.gap, GAP, 2);
                if ui.button(self.tr("Apply")).clicked() {
                    self.fill_gaps(brush, object, channel);
                }
            }
            _ => (),
        }
        let both = channel == PaintChannel::Support || channel == PaintChannel::Colour;
        let directed = matches!(brush.kind, "paint_tool_circle" | "paint_tool_sphere" | "paint_tool_triangle");
        if directed && (both || channel == PaintChannel::Seam) {
            if crate::controls::tick(ui, &mut brush.vertical, self.tr("Vertical")).changed() && brush.vertical {
                brush.horizontal = false;
            }
            // The seam tool has no horizontal brush.
            if both
                && crate::controls::tick(ui, &mut brush.horizontal, self.tr("Horizontal")).changed()
                && brush.horizontal
            {
                brush.vertical = false;
            }
        }
        if channel == PaintChannel::Colour && brush.kind == "paint_tool_fill" {
            crate::controls::tick(ui, &mut brush.edge_detection, self.tr("Edge detection"));
        }
        if channel == PaintChannel::Support {
            self.overhang_rows(ui, brush, object);
        }
    }

    fn overhang_rows(&mut self, ui: &mut Ui, brush: &mut Brush, object: usize) {
        let threshold = self.support_threshold(object);
        let highlight = self.tr("Highlight overhangs");
        if brush.kind != "paint_tool_gap_fill" {
            let label = self.tr("On highlighted overhangs only");
            let hint = self.tr("Allows painting only on facets selected by: \"%1%\"").replace("%1%", &highlight);
            crate::controls::tick(ui, &mut brush.overhang_only, label).tip(hint);
        }
        panel::separator(ui);
        ui.horizontal(|ui| {
            ui.label(highlight);
            let mut angle = *brush.overhang.get_or_insert(threshold as f32);
            if panel::slider(ui, &mut angle, ANGLE, 0) {
                brush.overhang = Some(angle);
                self.view = None;
            }
        })
        .response
        .tip(if threshold != 0 {
            format!("{}{threshold}", self.tr("Auto support threshold angle: "))
        } else {
            self.tr("No auto support")
        });
    }

    /// `get_selection_support_threshold_angle`: nothing unless the object gets automatic supports.
    fn support_threshold(&self, object: usize) -> i32 {
        let own = &self.editor.scene.model.objects[object].config;
        let all = &self.editor.scene.config;
        let get = |key| own.get(key).or_else(|| all.get(key)).and_then(|v| v.serialize().ok());
        let auto =
            get("enable_support").as_deref() == Some("1") && get("support_type").is_some_and(|t| t.ends_with("(auto)"));
        if auto { get("support_threshold_angle").and_then(|v| v.parse().ok()).unwrap_or(0) } else { 0 }
    }

    fn fill_gaps(&mut self, brush: &Brush, object: usize, channel: PaintChannel) {
        let gap = brush.gap;
        let result = self.editor.edit(|s| {
            for v in s.model.objects[object].volumes.iter_mut().filter(|v| v.is_model_part()) {
                let stroke = PaintStroke {
                    tool: PaintTool::GapFill(gap),
                    facet: 0,
                    hit: [0.; 3],
                    eye: [0.; 3],
                    transform: v.transform,
                    clip: None,
                    state: 0,
                    split: true,
                    partial: false,
                    highlight_degrees: 0.,
                    up: [0., 0., 1.],
                };
                orca_edit::paint(v, channel, stroke, |_, _| true).map_err(str::to_owned)?;
            }
            Ok::<_, String>(())
        });
        if let Err(e) = result {
            self.message = e;
        }
        self.view = None;
    }

    /// The help, "Erase all" and "Done". True if the tool is to close.
    fn paint_footer(&mut self, ui: &mut Ui, brush: &Brush, object: usize, channel: PaintChannel) -> bool {
        let rows: Vec<_> = shortcuts(channel, brush.kind)
            .into_iter()
            .map(|(keys, what)| {
                let keys: Vec<_> = keys.split('+').map(|k| self.tr(k)).collect();
                (keys.join("+"), self.tr(what))
            })
            .collect();
        let icon = self.icon("toolbar_tooltip");
        let painted = self.editor.scene.model.objects[object]
            .volumes
            .iter()
            .any(|v| !super::facets(v, Some(channel), 0).is_empty());
        let mut done = false;
        let width = ui.min_rect().width();
        ui.horizontal(|ui| {
            panel::help(ui, icon, &rows);
            if ui.add_enabled(painted, Button::new(self.tr("Erase all"))).clicked() {
                let result = self.editor.edit(|s| {
                    for v in s.model.objects[object].volumes.iter_mut().filter(|v| v.is_model_part()) {
                        *super::facets_mut(v, channel) = Default::default();
                    }
                    Ok::<_, String>(())
                });
                if let Err(e) = result {
                    self.message = e;
                }
                self.view = None;
            }
            done = panel::right(ui, width, |ui| ui.button(self.tr("Done")).clicked());
        });
        done
    }

    fn fuzzy_warning(&mut self, ui: &mut Ui, object: usize) {
        let o = &self.editor.scene.model.objects[object];
        let value = |c: &orca_config::DynamicConfig| c.get("fuzzy_skin").and_then(|v| v.serialize().ok());
        let now = value(&o.config).or_else(|| value(&self.editor.scene.config));
        if now.as_deref() != Some("disabled_fuzzy") {
            return;
        }
        panel::separator(ui);
        let warning = self.tr("Warning: Fuzzy skin is disabled, painted fuzzy skin will not take effect!");
        let colour = ui.visuals().warn_fg_color;
        ui.set_max_width(ui.min_rect().width());
        ui.add(Label::new(RichText::new(warning).color(colour)).wrap());
        let link = RichText::new(self.tr("Enable painted fuzzy skin for this object")).color(TEAL).underline();
        if ui.add(Label::new(link).sense(Sense::click())).clicked() {
            let result = self.editor.edit(|s| {
                let config = &mut s.model.objects[object].config;
                config.insert("fuzzy_skin", Value::Enum(FuzzySkinType::None as i32));
                Ok::<_, String>(())
            });
            if let Err(e) = result {
                self.message = e;
            }
        }
    }
}

/// `draw_color_button`: the number of a filament on its colour.
fn swatch(ui: &mut Ui, number: u8, colour: Color32, active: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(Vec2::splat(27.), Sense::click());
    let line = if active { TEAL } else { look::Look::of(ui).line };
    ui.painter().rect_stroke(rect, 4., Stroke::new(if active { 2. } else { 1. }, line), StrokeKind::Inside);
    ui.painter().rect_filled(rect.shrink(3.), 2., colour);
    let light = 299 * u32::from(colour.r()) + 587 * u32::from(colour.g()) + 114 * u32::from(colour.b());
    let ink = if light < 130_000 { Color32::WHITE } else { Color32::BLACK };
    let font = FontId::proportional(panel::TEXT);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, number, font, ink);
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, active, number.to_string()));
    r
}

/// The filaments that the parts and the paint of an object use, in order.
fn used_filaments(o: &orca_model::ModelObject) -> Vec<u8> {
    let mut used = std::collections::BTreeSet::new();
    for v in o.volumes.iter().filter(|v| v.is_model_part()) {
        used.insert(v.extruder_id(&o.config).clamp(1, 32) as u8);
        used.extend((1..=32).filter(|&s| v.mmu_segmentation_facets.uses_state(s)));
    }
    used.into_iter().collect()
}

/// `remap_filament_assignments`: `map[i]` takes the place of filament `i + 1`.
fn remap_filaments(o: &mut orca_model::ModelObject, map: &[u8]) {
    let to = |s: u8| s.checked_sub(1).and_then(|i| map.get(usize::from(i))).copied().unwrap_or(s);
    let object_config = o.config.clone();
    for v in o.volumes.iter_mut().filter(|v| v.is_model_part()) {
        v.mmu_segmentation_facets.remap_states(&v.mesh, &std::array::from_fn(|s| to(s as u8)));
        let now = v.extruder_id(&object_config).clamp(1, 32) as u8;
        let next = to(now);
        if next != now {
            let value = Value::Int(next.into());
            if v.config.int("extruder").is_some_and(|e| e != 0) {
                v.config.insert("extruder", value);
            } else {
                o.config.insert("extruder", value);
            }
        }
    }
}

/// The filament a number key chooses (`GLGizmosManager::on_char`): 1, 2 and 3 wait half a second for a second digit,
/// as there can be 32.
fn number_key(tens: &mut Option<(u8, f64)>, typed: Option<u8>, now: f64) -> Option<u8> {
    const LIMIT: u8 = 32;
    let starts = |d: u8| d > 0 && d * 10 <= LIMIT;
    match (*tens, typed) {
        (Some((first, at)), None) if now - at >= 0.5 => {
            *tens = None;
            Some(first)
        }
        (_, None) => None,
        (Some((first, at)), Some(d)) if now - at < 0.5 && first * 10 + d <= LIMIT => {
            *tens = None;
            Some(first * 10 + d)
        }
        (pending, Some(d)) => {
            *tens = starts(d).then_some((d, now));
            // Out of range, or too late: the waiting digit counts first.
            let chosen = if starts(d) { pending.map(|p| p.0) } else { Some(d) };
            chosen.filter(|&n| n > 0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn the_wheel_sizes_what_the_tool_does_within_its_limits() {
        let mut b = Brush::new("gizmo_fdm_supports");
        b.wheel(true);
        assert!((b.radius - 1.2).abs() < 1e-6);
        for _ in 0..50 {
            b.wheel(false);
        }
        assert_eq!(b.radius, 0.4);
        b.kind = "smart_fill";
        b.wheel(true);
        assert_eq!(b.angle, 31.);
        b.kind = "paint_tool_gap_fill";
        b.wheel(false);
        assert_eq!(b.gap, 0.);
    }

    #[test]
    fn remapping_moves_the_paint_and_the_filament_of_the_parts() {
        let mut app = App::new(Path::new("."));
        app.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
        let o = &mut app.editor.scene.model.objects[0];
        assert!(o.volumes[0].mmu_segmentation_facets.set_triangle_from_string(0, "8"));
        assert_eq!(used_filaments(o), [1, 2]);
        remap_filaments(o, &[3, 1, 2]);
        assert_eq!(used_filaments(o), [1, 3]);
        assert_eq!(o.volumes[0].extruder_id(&o.config), 3);
    }
}

#[cfg(test)]
mod number_tests {
    use super::number_key;

    #[test]
    fn filaments_above_nine_take_two_digits() {
        let mut tens = None;
        assert_eq!(number_key(&mut tens, Some(4), 0.), Some(4));
        assert_eq!(number_key(&mut tens, Some(1), 1.), None);
        assert_eq!(number_key(&mut tens, Some(2), 1.2), Some(12));
        assert_eq!(number_key(&mut tens, Some(3), 2.), None);
        assert_eq!(number_key(&mut tens, None, 2.6), Some(3));
        // 39 is out of range: 3 counts, then 9.
        assert_eq!(number_key(&mut tens, Some(3), 3.), None);
        assert_eq!(number_key(&mut tens, Some(9), 3.1), Some(9));
    }
}
