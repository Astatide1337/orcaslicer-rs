//! `GLGizmoCut3D::render_cut_plane_input_window` and `render_connectors_input_window`.
use super::*;
use crate::panel::im::{self, Im};
use crate::panel::tip;

/// `ColorRGBA::ORANGE`
const ORANGE: Color32 = Color32::from_rgb(235, 129, 67);
const MM_PER_INCH: f64 = 25.4;
/// `m_control_width` and `m_editing_window_width`
const CONTROL: f32 = 9. * im::FONT;
const EDITING: f32 = 1.45 * CONTROL + 11.;

/// What the rows of the panel share.
struct Rows {
    canvas: Rect,
    /// `m_label_width`
    names: f32,
    mm: String,
    tolerance: String,
    /// What the reset buttons say.
    back: String,
    icon: Option<Image<'static>>,
    /// The end of the sliders for sizes.
    mean: f32,
}

impl Rows {
    fn name(&self, im: &mut Im<'_>, name: &str) {
        im.align();
        im.text(name);
        im.same_line(self.names);
    }
    /// A slider of a share of the panel and the number behind it, at `x`. Gives where the next one starts.
    fn gauge(
        &self,
        im: &mut Im<'_>,
        id: &str,
        value: &mut f32,
        [low, high]: [f32; 2],
        (x, share): (f32, f32),
        (decimals, unit): (usize, &str),
    ) -> (f32, Response) {
        im.same_line(x);
        let slide = im.slider(id, value, low..=high, (share * EDITING).floor());
        let x = x + (share + 0.01) * EDITING;
        im.same_line(x);
        // A negative value stands for several that differ, and shows nothing.
        let mut shown = if *value < 0. { f32::NAN } else { *value };
        if im.drag(id, &mut shown, (0.29 * EDITING).floor(), decimals, unit) {
            *value = shown;
        }
        (x + 0.3 * EDITING, slide.r)
    }
    /// `render_slider_two_input`: a size of at least `low` and its tolerance.
    fn pair(&self, im: &mut Im<'_>, name: &str, [value, loose]: [&mut f32; 2], low: f32, most: f32) -> bool {
        self.name(im, name);
        let before = [*value, *loose];
        let unit = format!(" {}", self.mm);
        let low = if *value < 0. { -0.1 } else { low };
        let (x, _) = self.gauge(im, name, value, [low, self.mean], (self.names, 0.24), (2, &unit));
        let low = if *loose < 0. { -0.1 } else { 0. };
        let most = most.min(0.5 * self.mean);
        let id = format!("{name} tolerance");
        let (_, r) = self.gauge(im, &id, loose, [low, most], (x, 0.24), (2, &unit));
        tip(&r, self.canvas, &self.tolerance);
        before != [*value, *loose]
    }
    /// `render_angle_input` and `render_snap_specific_input`, for a value that is shown `scale` times as large.
    fn scaled(
        &self,
        im: &mut Im<'_>,
        [name, hint]: [&str; 2],
        value: &mut f32,
        first: f32,
        [low, high]: [f32; 2],
        (scale, unit): (f32, &str),
    ) -> bool {
        self.name(im, name);
        let mut shown = *value * scale;
        let old = shown;
        let (_, r) = self.gauge(im, name, &mut shown, [low, high], (self.names, 0.24), (0, unit));
        tip(&r, self.canvas, hint);
        let changed = (shown - old).abs() > 1e-4;
        if changed {
            *value = shown / scale;
        }
        let reset = self.reset(im, name, (*value - first).abs() > 1e-4);
        if reset {
            *value = first;
        }
        changed || reset
    }
    fn reset(&self, im: &mut Im<'_>, id: &str, on: bool) -> bool {
        im.same_line(0.);
        let r = im.reset(id, self.icon.clone(), on);
        tip(&r, self.canvas, &self.back);
        r.clicked()
    }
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
        let icon = self.icon("revert_btn");
        im::show(ctx, "cut_panel", anchor, canvas, |im| {
            let names = [
                "Connectors",
                "Type",
                "Style",
                "Shape",
                "Depth",
                "Size",
                "Rotation",
                "Groove",
                "Width",
                "Flap Angle",
                "Groove Angle",
                "Cut position",
                "Multiple",
                "Count",
                "Gap",
                "Spacing",
            ];
            let names = names.map(|n| self.tr(n));
            let rows = Rows {
                canvas,
                names: im.widest(names.iter().map(String::as_str)) + im::FONT + 20.,
                mm: self.tr("mm"),
                tolerance: self.tr("Tolerance"),
                back: self.tr("Reset"),
                icon,
                mean: (bounds.size().iter().sum::<f64>() / 9.) as f32,
            };
            let mut answer = None;
            if g.joinery.editing {
                self.connector_controls(im, g, &rows);
            } else {
                answer = self.plane_controls(im, g, &rows, (&bounds, offset), invalid_free(&invalid));
            }
            self.cut_warnings(im, g, &invalid, crosses);
            answer
        })
    }

    fn plane_controls(
        &mut self,
        im: &mut Im<'_>,
        g: &mut Gizmo,
        rows: &Rows,
        (bounds, offset): (&orca_geometry::BoundingBoxf3, [f64; 3]),
        sound: bool,
    ) -> Option<bool> {
        let connected = !g.joinery.placed.is_empty();
        let inches = self.desktop.flag("use_inches");
        let per_unit = if inches { MM_PER_INCH } else { 1. };
        let unit = if inches { self.cat.context("inches", "in").to_owned() } else { rows.mm.clone() };
        im.disabled(connected, |im| {
            rows.name(im, &self.tr("Mode"));
            let modes = [self.tr("Planar"), self.tr("Dovetail")];
            if let Some(mode) = im.plain_combo("mode", CONTROL, &modes, usize::from(g.joinery.mode == Joint::Groove)) {
                g.joinery.mode = [Joint::Plane, Joint::Groove][mode];
                g.parts = None;
            }
        });
        let [low, high] = g.seen_box(bounds);
        let size = (high - low) / per_unit;
        rows.name(im, &self.tr("Size"));
        im.text(&format!("{:.2} x {:.2} x {:.2} {unit}", size[0], size[1], size[2]));

        let initial = g.angles == [0.; 3] && g.center == bounds.center();
        rows.name(im, &self.tr("Cut position"));
        im.text("Z:");
        im.same_line(0.);
        let z = (g.center[2] + offset[2]) / per_unit;
        if let Some(z) = im.field("z", z, (0.3 * CONTROL).floor()) {
            let mut center = g.center;
            center[2] = z * per_unit - offset[2];
            g.move_center(&self.editor.scene.model.objects[g.selected], center);
            g.parts = None;
        }
        im.same_line(0.);
        let r = im.reset("plane", rows.icon.clone(), !initial);
        tip(&r, rows.canvas, &self.tr("Reset cutting plane"));
        if r.clicked() {
            g.reset_plane(bounds.center());
        }
        im.separator();
        if g.joinery.mode == Joint::Plane {
            let whole = g.parts.as_ref().is_some_and(|p| !p.both_sides());
            let off = !g.cut.upper.keep || !g.cut.lower.keep || g.cut.as_parts || whole;
            let name = self.tr(if connected { "Edit connectors" } else { "Add connectors" });
            if im.button(&name, !off).clicked() {
                g.joinery.editing = true;
                g.parts = None;
            }
        } else {
            self.groove_controls(im, g, rows);
        }
        im.separator();
        self.after_cut(im, g);
        im.separator();
        let keys = [
            (self.tr("Drag"), self.tr("Move cut line")),
            (format!("Shift+{}", self.tr("Drag")), self.tr("Draw cut line")),
        ];
        im.help(self.icon("toolbar_tooltip"), &keys);
        if g.joinery.mode == Joint::Plane {
            im.same_line(0.);
            let r = im.button(&rows.back, !initial || connected || g.parts.is_some());
            let hint = "Reset the cutting plane, remove connectors, and clear part assignments.";
            tip(&r, rows.canvas, &self.tr(hint));
            if r.clicked() {
                g.reset_plane(bounds.center());
                g.joinery.placed.clear();
            }
        }
        let ready = g.can_cut(&self.editor.scene.model.objects[g.selected], sound);
        let words = [self.tr("Perform cut"), self.tr("Cancel")];
        im.same_line(0.);
        im.right_aligned(words.iter().map(String::as_str));
        let cut = im.primary(&words[0], ready).clicked();
        im.same_line(0.);
        let cancel = im.button(&words[1], true).clicked();
        (cut || cancel).then_some(cut)
    }

    fn groove_controls(&mut self, im: &mut Im<'_>, g: &mut Gizmo, rows: &Rows) {
        let [w, h] = self.editor.scene.bed_size().map(|v| v as f32);
        let start = g.joinery.groove_start;
        let groove = &mut g.joinery.groove;
        im.coloured(&format!("{}: ", self.tr("Groove")), ORANGE);
        for (name, value, loose, first) in [
            ("Depth", &mut groove.depth, &mut groove.depth_tolerance, start.depth),
            ("Width", &mut groove.width, &mut groove.width_tolerance, start.width),
        ] {
            let most = (0.3 * *value).min(1.5);
            rows.pair(im, &self.tr(name), [&mut *value, &mut *loose], 1., most);
            if rows.reset(im, name, *value != first || *loose != 0.1) {
                (*value, *loose) = (first, 0.1);
            }
        }
        for (name, value, first, range) in [
            ("Flap Angle", &mut groove.flap_angle, start.flap_angle, FLAP),
            ("Groove Angle", &mut groove.angle, start.angle, ANGLE),
        ] {
            let name = self.tr(name);
            let ends = [*range.start(), *range.end()];
            rows.scaled(im, [&name, &name], value, first, ends, (1_f32.to_degrees(), "°"));
        }
        // `ImGui::Spacing`
        im.dummy(Vec2::ZERO);
        im.coloured(&format!("{}: ", self.tr("Multiple")), ORANGE);
        im.text(&self.tr("Count"));
        im.same_line(rows.names);
        if let Some(count) = im.steps("count", groove.count as i32, CONTROL) {
            groove.count = count.clamp(*COUNT.start() as i32, *COUNT.end() as i32) as usize;
        }
        if rows.reset(im, "count", groove.count != start.count) {
            groove.count = start.count;
        }
        im.disabled(groove.count == 1, |im| {
            let name = self.tr("Gap");
            rows.name(im, &name);
            let most = w.max(h) / groove.count.saturating_sub(1).max(1) as f32;
            let unit = format!("  {}", rows.mm);
            rows.gauge(im, &name, &mut groove.gap, [1., most], (rows.names, 0.42), (2, &unit));
            if rows.reset(im, "gap", groove.gap != start.gap || groove.count == 1) {
                groove.gap = start.gap;
            }
        });
        im.disabled(true, |im| {
            im.text(&self.tr("Spacing"));
            im.same_line(rows.names);
            im.text(&format!("{:.2}mm", groove.gap + groove.outer_width()));
        });
    }

    fn after_cut(&mut self, im: &mut Im<'_>, g: &mut Gizmo) {
        let connected = !g.joinery.placed.is_empty();
        im.text(&format!("{}: ", self.tr("After cut")));
        let as_parts = g.cut.as_parts;
        let names = [self.tr("Upper part"), self.tr("Lower part")];
        let checks = 3. * im::FONT + im.widest(names.iter().map(String::as_str));
        for (name, color, side) in [
            (&names[0], Color32::from_rgb(0, 255, 255), &mut g.cut.upper),
            (&names[1], Color32::from_rgb(255, 0, 255), &mut g.cut.lower),
        ] {
            im.align();
            // `render_color_marker`: a hexagon in the colour of the part
            let middle = im.at + vec2(9., 12.6);
            let corners = (0..6).map(|i| middle + 9. * Vec2::angled(std::f32::consts::TAU * i as f32 / 6.));
            im.ui.painter().add(Shape::convex_polygon(corners.collect(), color, Stroke::NONE));
            im.text("  ");
            im.same_line(0.);
            im.text(name);
            im.same_line(checks);
            im.disabled(connected || as_parts, |im| {
                let mut always = true;
                im.check(&self.tr("Keep"), if connected { &mut always } else { &mut side.keep });
            });
            im.same_line(0.);
            im.disabled(!side.keep || as_parts, |im| {
                if im.check(&self.tr("Place on cut"), &mut side.place).changed() {
                    side.flip = false;
                }
                im.same_line(0.);
                if im.check(&self.tr("Flip"), &mut side.flip).changed() {
                    side.place = false;
                }
            });
        }
        if g.parts.is_some() {
            g.cut.as_parts = false;
        }
        im.disabled(connected || g.parts.is_some() || g.joinery.mode == Joint::Groove, |im| {
            im.check(&self.tr("Cut to parts"), &mut g.cut.as_parts);
        });
        if g.cut.as_parts {
            g.cut.upper = CutSide { keep: true, place: false, flip: false };
            g.cut.lower = g.cut.upper;
        }
    }

    fn connector_controls(&mut self, im: &mut Im<'_>, g: &mut Gizmo, rows: &Rows) {
        g.joinery.show_selected();
        im.separator();
        im.align();
        im.coloured(&self.tr("Connectors"), ORANGE);
        im.same_line(rows.names);
        let any = !g.joinery.placed.is_empty();
        let r = im.reset("connectors", rows.icon.clone(), any);
        tip(&r, rows.canvas, &self.tr("Remove connectors"));
        if r.clicked() {
            g.joinery.placed.clear();
        }
        im.same_line(0.);
        if im.button(&self.tr("Flip cut plane"), any).clicked() {
            g.flip_plane();
        }
        let j = &mut g.joinery;
        im.text(&self.tr("Type"));
        let mut place = rows.names;
        let mut changed = false;
        for (kind, name) in
            [(ConnectorKind::Plug, "Plug"), (ConnectorKind::Dowel, "Dowel"), (ConnectorKind::Snap, "Snap")]
        {
            im.same_line(std::mem::take(&mut place));
            if im.radio(&self.tr(name), j.kind == Some(kind)).clicked() {
                j.kind = Some(kind);
                changed = true;
            }
        }
        if changed {
            match j.kind {
                Some(ConnectorKind::Dowel) => j.tapered = Some(false),
                Some(ConnectorKind::Snap) => j.shape = Some(3),
                _ => (),
            }
            j.apply_look();
        }
        for (name, off, choices) in [
            ("Style", j.kind != Some(ConnectorKind::Plug), &["Prism", "Frustum"][..]),
            ("Shape", j.kind == Some(ConnectorKind::Snap), &["Triangle", "Square", "Hexagon", "Circle"]),
        ] {
            im.disabled(off, |im| {
                rows.name(im, &self.tr(name));
                let texts: Vec<_> = choices.iter().map(|c| self.tr(c)).collect();
                let now = if name == "Style" { j.tapered.map(usize::from) } else { j.shape };
                if let Some(i) = im.combo(name, EDITING.floor(), &texts, now.unwrap_or(usize::MAX)) {
                    match name {
                        "Style" => j.tapered = Some(i == 1),
                        _ => j.shape = Some(i),
                    }
                    j.apply_look();
                }
            });
        }
        // The slider is for the diameter.
        let mut size = [2. * j.radius, 2. * j.radial];
        let low = if j.kind == Some(ConnectorKind::Snap) && size[0] > 0. { size[0] } else { 1. };
        if rows.pair(im, &self.tr("Depth"), [&mut j.height, &mut j.tolerance], low, f32::MAX) {
            let (height, loose) = (j.height, j.tolerance);
            j.apply(|c| {
                if height > 0. {
                    c.height = height;
                }
                if loose >= 0. {
                    c.height_tolerance = loose;
                }
            });
        }
        let [diameter, loose] = &mut size;
        if rows.pair(im, &self.tr("Size"), [diameter, loose], 1., f32::MAX) {
            [j.radius, j.radial] = size.map(|v| 0.5 * v);
            let (radius, loose) = (j.radius, j.radial);
            j.apply(|c| {
                if radius > 0. {
                    c.radius = radius;
                }
                if loose >= 0. {
                    c.radius_tolerance = loose;
                }
            });
        }
        let name = self.tr("Rotation");
        if rows.scaled(im, [&name, &name], &mut j.angle, 0., [0., 180.], (1_f32.to_degrees(), "°")) {
            let angle = j.angle;
            j.apply(|c| c.z_angle = angle);
        }
        if j.kind == Some(ConnectorKind::Snap) {
            let top = 100. * j.snap_space;
            for (name, hint, value, first, ends) in [
                ("Bulge", "Bulge proportion related to radius", &mut j.snap_bulge, 0.15, [5., top]),
                ("Space", "Space proportion related to radius", &mut j.snap_space, 0.3, [10., 50.]),
            ] {
                rows.scaled(im, [&self.tr(name), &self.tr(hint)], value, first, ends, (100., " %"));
            }
        }
        im.separator();
        let keys = [
            (self.tr("Left mouse button"), self.tr("Add connector")),
            (self.tr("Right mouse button"), self.tr("Remove connector")),
            (self.tr("Drag"), self.tr("Move connector")),
            (format!("Shift+{}", self.tr("Left mouse button")), self.tr("Add connector to selection")),
            (format!("Alt+{}", self.tr("Left mouse button")), self.tr("Remove connector from selection")),
            ("Ctrl+A".to_owned(), self.tr("Select all connectors")),
        ];
        im.help(self.icon("toolbar_tooltip"), &keys);
        im.same_line(0.);
        let words = [self.tr("Confirm connectors"), self.tr("Cancel")];
        im.right_aligned(words.iter().map(String::as_str));
        if im.primary(&words[0], true).clicked() {
            g.joinery.selected.fill(false);
            g.joinery.known();
            g.joinery.editing = false;
        }
        im.same_line(0.);
        if im.button(&words[1], true).clicked() {
            g.joinery.placed.clear();
            g.joinery.editing = false;
        }
    }

    /// `render_input_window_warning`.
    fn cut_warnings(&mut self, im: &mut Im<'_>, g: &Gizmo, invalid: &connectors::Invalid, crosses: bool) {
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
        if !texts.is_empty() {
            im.separator();
        }
        for text in texts {
            im.coloured(&text, im::WARNING);
        }
    }
}

fn invalid_free(invalid: &connectors::Invalid) -> bool {
    invalid.outside_contour.is_empty() && invalid.outside_object.is_empty() && !invalid.overlap
}
