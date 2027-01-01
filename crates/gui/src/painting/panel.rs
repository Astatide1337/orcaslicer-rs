//! The panels of the four painting tools: GLGizmoFdmSupports.cpp, GLGizmoSeam.cpp,
//! GLGizmoFuzzySkin.cpp and GLGizmoMmuSegmentation.cpp.
use super::Brush;
use crate::{
    App,
    panel::{
        self,
        im::{self, FONT, Im, NUMBER},
    },
};
use eframe::egui::*;
use orca_config::{Value, enums::FuzzySkinType};
use orca_edit::{PaintChannel, PaintStroke, PaintTool};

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
    /// `CursorRadiusMin` and `CursorRadiusMax` of each tool
    fn radius_range(&self) -> std::ops::RangeInclusive<f32> {
        match self.channel {
            Some(PaintChannel::Colour) => 0.1..=8.,
            Some(PaintChannel::Seam) => 0.05..=8.,
            _ => 0.4..=8.,
        }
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
        let done = im::show(ctx, brush.tool(), anchor, canvas, |im| {
            if channel == PaintChannel::Colour {
                self.filament_buttons(im, &mut brush, object, &palette);
            }
            self.tool_buttons(im, &mut brush, channel, canvas);
            self.tool_values(im, &mut brush, object, channel, canvas);
            im.separator();
            let done = self.paint_footer(im, &brush, object, channel);
            if channel == PaintChannel::FuzzySkin {
                self.fuzzy_warning(im, object);
            }
            done
        });
        if !done {
            self.prepare.brush = Some(brush);
        }
    }

    fn filament_buttons(&mut self, im: &mut Im<'_>, brush: &mut Brush, object: usize, palette: &[Color32]) {
        im.text(&self.tr("Filaments"));
        brush.state = brush.state.clamp(1, palette.len().max(1) as u8);
        let canvas = im.ui.ctx().content_rect();
        im.space = Vec2::splat(7.);
        if let Some((slot, r)) = swatches(im, palette, brush.state) {
            let hint = self.tr("Shortcut Key %d").replace("%d", &slot.to_string());
            panel::tip(&r, canvas, &hint);
            if r.clicked() {
                brush.state = slot;
            }
        }
        if im.tree(&self.tr("Remap filaments")) {
            self.remap(im, brush, object, palette);
        }
        im.space = Vec2::splat(10.);
        im.dummy(vec2(0., FONT * 0.1));
    }

    /// `render_filament_remap_ui`: which filament takes the place of each that the object uses.
    fn remap(&mut self, im: &mut Im<'_>, brush: &mut Brush, object: usize, palette: &[Color32]) {
        let used = used_filaments(&self.editor.scene.model.objects[object]);
        brush.remap.resize(palette.len(), 0);
        for (i, to) in brush.remap.iter_mut().enumerate() {
            if *to == 0 || *to > palette.len() as u8 {
                *to = i as u8 + 1;
            }
        }
        let colour = |slot: u8| palette[usize::from(slot) - 1];
        for (i, from) in used.into_iter().filter(|&f| usize::from(f) <= palette.len()).enumerate() {
            if i % ROW != 0 {
                im.same_line(0.);
            }
            let to = &mut brush.remap[usize::from(from) - 1];
            let open = im.ui.ctx().data(|d| d.get_temp(Id::new("remap"))) == Some(from);
            let r = im.swatch("from", from, colour(from), colour(*to), open);
            if *to != from {
                panel::tip(&r, im.ui.ctx().content_rect(), &format!("{from} >> {to}"));
            }
            let mut shown = false;
            im.popup(&r, |im| {
                shown = true;
                im.space = Vec2::splat(7.);
                im.text(&self.tr("To:"));
                if let Some((slot, r)) = swatches(im, palette, *to)
                    && r.clicked()
                {
                    *to = slot;
                    im.ui.close();
                }
            });
            if shown {
                im.ui.ctx().data_mut(|d| d.insert_temp(Id::new("remap"), from));
            } else if open {
                im.ui.ctx().data_mut(|d| d.remove::<u8>(Id::new("remap")));
            }
        }
        im.dummy(Vec2::ZERO);
        let mapped = brush.remap.iter().enumerate().any(|(i, &to)| usize::from(to) != i + 1);
        if im.button(&self.tr("Remap"), mapped).clicked() {
            let map = std::mem::take(&mut brush.remap);
            self.edit_paint(|s| {
                remap_filaments(&mut s.model.objects[object], &map);
                Ok(())
            });
        }
        if mapped {
            im.same_line(0.);
            if im.button(&self.tr("Reset"), true).clicked() {
                brush.remap.clear();
            }
        }
    }

    /// One step that changes what is painted.
    fn edit_paint(&mut self, edit: impl FnOnce(&mut crate::scene::Scene) -> Result<(), String>) {
        if let Err(e) = self.editor.edit(edit) {
            self.message = e;
        }
        self.view = None;
    }

    fn tool_buttons(&mut self, im: &mut Im<'_>, brush: &mut Brush, channel: PaintChannel, canvas: Rect) {
        let first = match channel {
            PaintChannel::Support | PaintChannel::Seam => 1.3,
            PaintChannel::FuzzySkin | PaintChannel::Colour => 1.5,
        };
        if channel != PaintChannel::Colour {
            im.align();
        }
        im.text(&self.tr("Tool type"));
        for (i, &(kind, icon, name)) in tools(channel).iter().enumerate() {
            if i > 0 {
                im.same_line((12. + 1.75 * FONT) * i as f32 + first * FONT);
            }
            let dark = if self.dark { "_dark" } else { "" };
            let icon = self.icon(&format!("{icon}{dark}")).or_else(|| self.icon(icon));
            let name = self.tr(name);
            let r = im.choice(icon, &name, brush.kind == kind);
            panel::tip(&r, canvas, &name);
            if r.clicked() {
                brush.kind = kind;
            }
        }
        im.dummy(vec2(0., FONT * 0.1));
    }

    fn tool_values(&mut self, im: &mut Im<'_>, brush: &mut Brush, object: usize, channel: PaintChannel, canvas: Rect) {
        const NAMES: [&str; 6] =
            ["Brush size", "Smart fill angle", "Gap area", "Edge detection", "Height range", "Highlight overhangs"];
        let names = NAMES.map(|name| self.tr(name));
        let [size, angle, gap, edge, height, overhang] = &names;
        let past = |name: &str, em: f32| im.width(name) + em * FONT;
        let [size_left, angle_left, gap_left] = [size, angle, gap].map(|name| past(name, 1.5));
        // Where the sliders of the tool begin
        let left = match channel {
            PaintChannel::Support => {
                size_left.max(angle_left).max(gap_left).max(past(overhang, 1.5)).max(past(&self.tr("Gap fill"), 1.5))
            }
            PaintChannel::Seam => past(size, 1.),
            PaintChannel::FuzzySkin if brush.kind == "smart_fill" => angle_left.max(size_left),
            PaintChannel::FuzzySkin => size_left,
            PaintChannel::Colour => {
                size_left.max(angle_left).max(gap_left + 8.).max(past(edge, 1.)).max(past(height, 2.)) + 8.
            }
        };
        let colon = if channel == PaintChannel::Colour { ":" } else { "" };
        let range = brush.radius_range();
        match brush.kind {
            "paint_tool_circle" | "paint_tool_sphere" => {
                row(im, size, left, &mut brush.radius, range);
            }
            "paint_tool_height_range" => {
                row(im, &format!("{height}:"), left, &mut brush.height, HEIGHT);
            }
            "smart_fill" => {
                row(im, angle, left, &mut brush.angle, ANGLE);
            }
            "paint_tool_fill" => {
                if brush.edge_detection {
                    row(im, angle, left, &mut brush.angle, ANGLE);
                } else {
                    // The original keeps -1 here, which the slider then takes for its lowest value.
                    brush.angle = 0.;
                }
                im.check(edge, &mut brush.edge_detection);
            }
            "paint_tool_gap_fill" => {
                row(im, &format!("{gap}{colon}"), left, &mut brush.gap, GAP);
                if im.button(&self.tr("Apply"), true).clicked() {
                    self.fill_gaps(brush, object, channel);
                }
            }
            _ => (),
        }
        let both = channel == PaintChannel::Support || channel == PaintChannel::Colour;
        let directed = matches!(brush.kind, "paint_tool_circle" | "paint_tool_sphere" | "paint_tool_triangle");
        if directed && (both || channel == PaintChannel::Seam) {
            if im.check(&self.tr("Vertical"), &mut brush.vertical).changed() && brush.vertical {
                brush.horizontal = false;
            }
            // The seam tool has no horizontal brush.
            if both && im.check(&self.tr("Horizontal"), &mut brush.horizontal).changed() && brush.horizontal {
                brush.vertical = false;
            }
        }
        if channel != PaintChannel::Support {
            return;
        }
        if brush.kind != "paint_tool_gap_fill" {
            let r = im.check(&self.tr("On highlighted overhangs only"), &mut brush.overhang_only);
            let hint = self.tr("Allows painting only on facets selected by: \"%1%\"").replace("%1%", overhang);
            panel::tip(&r, canvas, &hint);
        }
        im.separator();
        let threshold = self.support_threshold(object);
        let mut angle = *brush.overhang.get_or_insert(threshold as f32);
        let (slide, r) = row(im, overhang, left, &mut angle, ANGLE);
        let auto = if threshold != 0 {
            format!("{}{threshold}", self.tr("Auto support threshold angle: "))
        } else {
            self.tr("No auto support")
        };
        panel::tip(&r, canvas, &format!("{}\n{auto}", self.tr("Highlight faces according to overhang angle.")));
        if slide {
            brush.overhang = Some(angle);
            self.view = None;
        }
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
        self.edit_paint(|s| {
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
                orca_edit::paint(v, channel, stroke, |_, _| true)?;
            }
            Ok(())
        });
    }

    /// The help, "Erase all" and "Done". True if the tool is to close.
    fn paint_footer(&mut self, im: &mut Im<'_>, brush: &Brush, object: usize, channel: PaintChannel) -> bool {
        let rows: Vec<_> = shortcuts(channel, brush.kind)
            .into_iter()
            .map(|(keys, what)| {
                let keys: Vec<_> = keys.split('+').map(|k| self.tr(k)).collect();
                (keys.join("+"), self.tr(what))
            })
            .collect();
        let volumes = &self.editor.scene.model.objects[object].volumes;
        let painted = volumes.iter().any(|v| !super::facets(v, Some(channel), 0).is_empty());
        im.help(self.icon("toolbar_tooltip"), &rows);
        im.same_line(0.);
        if im.button(&self.tr("Erase all"), painted).clicked() {
            self.edit_paint(|s| {
                for v in s.model.objects[object].volumes.iter_mut().filter(|v| v.is_model_part()) {
                    *super::facets_mut(v, channel) = Default::default();
                }
                Ok(())
            });
        }
        im.same_line(0.);
        let done = self.tr("Done");
        im.right_aligned([done.as_str()]);
        im.button(&done, true).clicked()
    }

    fn fuzzy_warning(&mut self, im: &mut Im<'_>, object: usize) {
        let o = &self.editor.scene.model.objects[object];
        let value = |c: &orca_config::DynamicConfig| c.get("fuzzy_skin").and_then(|v| v.serialize().ok());
        let now = value(&o.config).or_else(|| value(&self.editor.scene.config));
        if now.as_deref() != Some("disabled_fuzzy") {
            return;
        }
        im.separator();
        let warning = self.tr("Warning: Fuzzy skin is disabled, painted fuzzy skin will not take effect!");
        if im.repair(&warning, FONT * 1.3, &self.tr("Enable painted fuzzy skin for this object")) {
            self.edit_paint(|s| {
                let config = &mut s.model.objects[object].config;
                config.insert("fuzzy_skin", Value::Enum(FuzzySkinType::None as i32));
                Ok(())
            });
        }
    }
}

/// The filaments in one line of a panel.
const ROW: usize = 8;

/// A button for each filament. Gives the one under the pointer.
fn swatches(im: &mut Im<'_>, palette: &[Color32], active: u8) -> Option<(u8, Response)> {
    let mut over = None;
    for (i, &colour) in palette.iter().enumerate() {
        if i % ROW != 0 {
            im.same_line(0.);
        }
        let slot = i as u8 + 1;
        let r = im.swatch("filament", slot, colour, colour, active == slot);
        if r.hovered() || r.clicked() {
            over = Some((slot, r));
        }
    }
    over
}

/// A name, its slider and the number behind it. Tells whether the value changed, and gives the slider.
fn row(
    im: &mut Im<'_>,
    name: &str,
    left: f32,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> (bool, Response) {
    const SLIDER: f32 = 7. * FONT;
    im.align();
    im.text(name);
    im.same_line(left);
    let (low, high) = (*range.start(), *range.end());
    let slide = im.slider(name, value, range, SLIDER);
    im.same_line(left + SLIDER + 12.);
    let typed = im.drag(name, value, NUMBER, 2, "");
    *value = value.clamp(low, high);
    (slide.changed || typed, slide.r)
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
