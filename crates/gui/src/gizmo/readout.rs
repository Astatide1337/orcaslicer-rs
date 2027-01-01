//! GLGizmoMeasure presentation uses a rounded conversion factor, including
//! for XYZ. The clipboard contains the same string that is on screen.
use super::*;
use crate::panel::im::{Im, MARGIN, PAD, PLAIN, WARNING};
const EPSILON: f64 = 1e-4;
#[derive(Clone, Copy, Default)]
pub(super) struct Units(pub bool);
impl Units {
    pub fn convert(self, v: f64) -> f64 {
        if self.0 { v * 0.0393700787 } else { v }
    }
    fn length(self, v: f64) -> String {
        format!("{:.3} {}", self.convert(v), if self.0 { "in" } else { "mm" })
    }
    fn xyz(self, p: [f64; 3]) -> String {
        let [x, y, z] = p.map(|v| self.convert(v));
        format!("X: {x:.3}, Y: {y:.3}, Z: {z:.3}")
    }
    fn rows(self, result: &measure::Measurement) -> Vec<(&'static str, String)> {
        let mut out = vec![];
        if let Some(a) = result.angle {
            out.push(("Angle", format!("{:.3}°", a.radians.to_degrees())))
        }
        let strict = result.strict.filter(|d| result.infinite.is_none_or(|i| (i.length - d.length).abs() > EPSILON));
        if let Some(d) = result.infinite {
            out.push((if strict.is_some() { "Perpendicular distance" } else { "Distance" }, self.length(d.length)));
        }
        if let Some(d) = strict {
            out.push(("Direct distance", self.length(d.length)))
        }
        if let Some(p) = result.xyz
            && DVec3::from(p).length() > EPSILON
        {
            out.push(("Distance XYZ", self.xyz(p)));
        }
        out
    }
}
#[derive(Clone, Copy)]
pub(super) enum AssemblyEdit {
    Coincide,
    Parallel,
    Flip,
    Gap(f64),
    Rotate(f64),
    Move(DVec3),
}

impl Gizmo {
    pub(super) fn apply_assembly(
        &self,
        scene: &mut Scene,
        edit: AssemblyEdit,
        on_bed: bool,
    ) -> Result<Transformation, String> {
        let [first, second] = self.picks.as_slice() else { return Err("Pick two faces".into()) };
        if first.hit.key() == second.hit.key() {
            return Err("Pick faces on separate parts".into());
        }
        let same_copy = first.hit.key().0 == second.hit.key().0 && first.hit.instance == second.hit.instance;
        let object = &mut scene.model.objects[second.hit.object];
        let instance = &mut object.instances[second.hit.instance];
        let (rotation, shift) = if let AssemblyEdit::Move(shift) = edit {
            (DQuat::IDENTITY, shift)
        } else {
            let plane = |p: &Selection| match p.feature {
                Picked::Plane { origin, normal, .. } => Ok((DVec3::from(origin), DVec3::from(normal).normalize())),
                _ => Err("Pick planar faces"),
            };
            let (a, n) = plane(first)?;
            let (b, m) = plane(second)?;
            let (q, shift) = match edit {
                AssemblyEdit::Coincide => {
                    let q = if n.dot(m) > -1. + 1e-3 { DQuat::from_rotation_arc(m, -n) } else { DQuat::IDENTITY };
                    (q, a + self.offset * n - q * b)
                }
                AssemblyEdit::Parallel => {
                    let q = DQuat::from_rotation_arc(m, -n);
                    let origin =
                        DVec3::from(if same_copy { second.hit.world.offset() } else { instance.transform.offset() });
                    (q, origin - q * origin)
                }
                AssemblyEdit::Flip => {
                    let axis = if m.x.abs() > 1. - 1e-3 { DVec3::Y } else { DVec3::X };
                    let q = DQuat::from_axis_angle((axis - m * axis.dot(m)).normalize(), std::f64::consts::PI);
                    (q, b - q * b)
                }
                AssemblyEdit::Gap(gap) => (DQuat::IDENTITY, n * (gap - n.dot(b - a))),
                AssemblyEdit::Rotate(degrees) => {
                    let q = DQuat::from_axis_angle(m, degrees.to_radians());
                    (q, b - q * b)
                }
                AssemblyEdit::Move(_) => unreachable!(),
            };
            (q, shift)
        };
        let mut delta = Transformation::from_linear(glam::DMat3::from_quat(rotation).transpose().to_cols_array_2d());
        delta.set_offset(shift.to_array());
        if same_copy {
            let part = &mut object.volumes[second.hit.volume];
            part.transform =
                instance.transform.inverse().compose(delta).compose(instance.transform).compose(part.transform);
        } else {
            instance.transform = delta.compose(instance.transform);
            if on_bed && object.auto_drop {
                let index = second.hit.instance;
                let z = object.instance_bounding_box(&object.instances[index], false).min[2];
                if z > -0.001 {
                    let transform = &mut object.instances[index].transform;
                    let [x, y, _] = transform.offset();
                    transform.set_offset([x, y, transform.offset()[2] - z]);
                }
            }
        }
        let world =
            object.instances[second.hit.instance].transform.compose(object.volumes[second.hit.volume].transform);
        Ok(world)
    }

    fn selection_rows(&mut self, im: &mut Im<'_>, app: &mut App, names: [&str; 2], space: f32) {
        let labels = names.map(|name| app.tr(name));
        let cap = im.widest(labels.iter().map(String::as_str)) * 1.2;
        let reset = app.icon("revert_btn");
        let tip = app.tr("Reset");
        let unit = app.tr(if self.units.0 { "in" } else { "mm" });
        const COLOURS: [Color32; 2] = [Color32::from_rgb(64, 191, 191), Color32::from_rgb(191, 64, 191)];
        for (i, (name, colour)) in labels.iter().zip(COLOURS).enumerate() {
            let feature = match self.picks.get(i) {
                None => app.tr("None"),
                Some(p) => {
                    let what = match (p.source.as_ref().unwrap_or(&p.feature), p.center, p.source.is_some()) {
                        (Picked::Edge(..), true, _) => "Center of edge",
                        (Picked::Circle { .. }, true, _) => "Center of circle",
                        (Picked::Edge(..), _, true) => "Point on edge",
                        (Picked::Circle { .. }, _, true) => "Point on circle",
                        (Picked::Plane { .. }, _, true) => "Point on plane",
                        (Picked::Edge(..), ..) => "Edge",
                        (Picked::Circle { .. }, ..) => "Circle",
                        (Picked::Plane { .. }, ..) => "Plane",
                        (Picked::Point(_), ..) => "Vertex",
                    };
                    let (size, length) = match &p.feature {
                        Picked::Edge([a, b], _) => ("Length", DVec3::from(*a).distance((*b).into())),
                        Picked::Circle { radius, .. } => ("Diameter", 2. * radius),
                        _ => ("", 0.),
                    };
                    let what = app.tr(what);
                    if size.is_empty() {
                        what
                    } else {
                        format!("{what} ({}: {:.3} {unit})", app.tr(size), self.units.convert(length))
                    }
                }
            };
            // In Assembly the hint above the first row takes its alignment.
            if i > 0 || self.id != "gizmo_assembly" {
                im.align();
            }
            im.coloured(name, colour);
            im.same_line(cap + space);
            im.coloured(&feature, colour);
            if i < self.picks.len() {
                im.same_line(cap + im.width(&feature) + 2. * space);
                if im.glyph(("reset", i), reset.clone(), &tip).clicked() {
                    self.reset_pick(i);
                }
            }
        }
        if self.promoted {
            let text = app.tr("Feature 1 has been reset, \nfeature 2 has been feature 1");
            im.wrapped(&text, f32::INFINITY, im.ui.visuals().text_color());
        }
    }

    fn results(&self, im: &mut Im<'_>, app: &mut App) -> Result<Option<AssemblyEdit>, String> {
        let assembly = self.id == "gizmo_assembly";
        if !assembly {
            im.text(&app.tr("Measure"));
        }
        let [a, b] = self.picks.as_slice() else {
            im.nothing();
            return Ok(None);
        };
        if assembly && self.assembly_mode == 0 {
            im.nothing();
            return Ok(None);
        }
        let result = measure::measure(a.feature.feature(), b.feature.feature(), true)?;
        let mut rows: Vec<_> = self
            .units
            .rows(&result)
            .into_iter()
            .filter(|(label, _)| !assembly || *label == "Direct distance")
            .map(|(label, value)| {
                let value = value
                    .rsplit_once(' ')
                    .filter(|(_, unit)| matches!(*unit, "in" | "mm"))
                    .map_or_else(|| value.clone(), |(n, unit)| format!("{n} {}", app.tr(unit)));
                (app.tr(label), value)
            })
            .collect();
        let diff = |distance: measure::Distance| (DVec3::from(distance.to) - DVec3::from(distance.from)).to_array();
        let xyz = result
            .xyz
            .filter(|p| DVec3::from(*p).length() > EPSILON)
            .or_else(|| result.infinite.or(result.strict).map(diff))
            .unwrap_or_default()
            .map(|v| self.units.convert(v));
        let axes = [
            ("X:", Color32::from_rgb(255, 60, 91)),
            ("Y:", Color32::from_rgb(100, 200, 24)),
            ("Z:", Color32::from_rgb(47, 136, 233)),
        ];
        let show_xyz = DVec3::from(xyz).length() > 0.01;
        // `ImGui::BeginTable` leaves 8 between columns and 2 above and below each row, and nothing else.
        let gap = 8.;
        let row = |im: &mut Im<'_>, by: f32| im.at.y += by;
        let input = im.width("-100.00") * 1.2;
        let label_column =
            im.widest(rows.iter().map(|(label, _)| label.as_str()).chain(show_xyz.then_some("X:"))) + MARGIN.x + gap;
        let value_column = label_column
            + im.widest(rows.iter().map(|(_, value)| value.as_str())).max(if show_xyz { input } else { 0. })
            + gap;
        let icon = app.icon(if app.desktop.flag("dark_color_mode") { "copy_menu_dark" } else { "copy_menu" });
        let tip = app.tr("Copy to clipboard");
        for (i, (label, value)) in rows.drain(..).enumerate() {
            row(im, 2.);
            im.coloured(&label, look::TEAL);
            im.same_line(label_column);
            im.text(&value);
            im.same_line(value_column);
            if im.glyph(("copy", i), icon.clone(), &tip).clicked() {
                im.ui.ctx().copy_text(format!("{label}: {value}"));
            }
            row(im, 2. - im.space.y);
        }
        let mut edit = None;
        if show_xyz {
            let can_move = assembly && result.can_set_xyz && a.hit.key() != b.hit.key();
            for (i, ((axis, color), value)) in axes.into_iter().zip(xyz).enumerate() {
                row(im, 2.);
                im.coloured(axis, color);
                im.same_line(label_column);
                let enabled = can_move && (i < 2 || a.hit.object == b.hit.object);
                if let Some(next) = im.input(axis, value, input, enabled)
                    && (next - value).abs() > EPSILON
                {
                    let scale = if self.units.0 { 1. / 0.0393700787 } else { 1. };
                    let mut displacement = DVec3::ZERO;
                    displacement[i] = (next - value) * scale;
                    edit = Some(AssemblyEdit::Move(displacement));
                }
                row(im, 2. - im.space.y);
            }
        }
        row(im, im.space.y);
        Ok(edit)
    }
}

impl App {
    pub(crate) fn measure_panel(&mut self, im: &mut Im<'_>, g: &mut Gizmo) -> bool {
        let assembly = g.id == "gizmo_assembly";
        let space = 2. * im.width("  ");
        im.pad = PLAIN;
        let mut edit = None;
        if assembly {
            let moving = im.width(&self.tr("(Moving)"));
            let modes = ["Face and face assembly", "Point and point assembly"].map(|s| self.tr(s));
            im.align();
            im.text(&self.tr("Mode"));
            im.same_line(moving + 2.5 * space);
            if let Some(mode) = im.combo("mode", im.width(&modes[1]) * 1.1 + im.pad.x * 18., &modes, g.assembly_mode)
                && mode != g.assembly_mode
            {
                g.assembly_mode = mode;
                g.restart_measure();
            }
            let tip = if g.assembly_mode == 0 {
                "Select 2 faces on objects and\nmake objects assemble together."
            } else {
                "Select 2 points or circles on objects and\nspecify distance between them."
            };
            im.align();
            im.text(&self.tr(tip));
        }
        let names = match (assembly, g.assembly_mode) {
            (true, 0) => ["Face 1 (Fixed)", "Face 2 (Moving)"],
            (true, _) => ["Point 1 (Fixed)", "Point 2 (Moving)"],
            _ => ["Selection 1", "Selection 2"],
        };
        g.selection_rows(im, self, names, space);
        let two = match g.picks.as_slice() {
            [a, b] => Some((a, b)),
            _ => None,
        };
        let pose = two
            .filter(|(a, b)| assembly && a.hit.key() != b.hit.key())
            .map(|(a, b)| measure::assembly(a.feature.feature(), b.feature.feature()))
            .filter(|p| p.reverse_second);
        if let Some(pose) = &pose {
            let label = self.tr("Center coincidence");
            if im.primary(&label, pose.coincide).clicked() {
                edit = Some(AssemblyEdit::Coincide);
            }
            im.same_line(im.width(&label) + 2. * (im.pad.x + space));
            if im.button(&self.tr("Parallel"), pose.set_parallel).clicked() {
                edit = Some(AssemblyEdit::Parallel);
            }
        }
        im.separator();
        if let Some(pose) = pose {
            let wide = im.width("-100.00") * 1.2;
            if im.check(&self.tr("Flip by Face 2"), &mut g.assembly_flip).changed() {
                edit = Some(AssemblyEdit::Flip);
            }
            if let Some(gap) = pose.parallel_distance {
                // Without what rounding leaves of a sign
                let gap = if gap.abs() < 1e-5 { 0. } else { gap };
                let label = self.tr("Parallel distance:");
                im.text(&label);
                im.same_line(im.width(&label) + 2. * im.pad.x + space);
                if let Some(next) = im.input("gap", f64::from(gap), wide, true)
                    && (next - f64::from(gap)).abs() > EPSILON
                {
                    edit = Some(AssemblyEdit::Gap(next));
                }
            }
            if pose.around_center {
                let label = self.tr("Rotate around center:");
                im.text(&label);
                let column = im.width(&label) + 2. * im.pad.x + space;
                im.same_line(column);
                if let Some(next) = im.input("rotate", 0., wide, true)
                    && next.abs() > EPSILON
                {
                    edit = Some(AssemblyEdit::Rotate(next));
                }
                im.same_line(column + wide + space / 2.);
                im.text("°");
            }
        }
        match g.results(im, self) {
            Ok(next) => edit = edit.or(next),
            Err(e) => self.message = e,
        }
        im.separator();
        let shortcuts = [
            ("Left mouse button", "Select"),
            ("Shift+Left mouse button", "Select point"),
            ("Delete", "Restart selection"),
            ("Esc", "Cancel a feature until exit"),
        ]
        .map(|(keys, what)| (self.tr(keys), self.tr(what)));
        im.pad = PAD;
        im.help(self.icon("toolbar_tooltip"), &shortcuts);
        im.same_line(0.);
        let done = self.tr("Done");
        im.right_aligned([done.as_str()]);
        let close = im.button(&done, true).clicked();

        let same_mesh = g.picks.len() == 1 || two.is_some_and(|(a, b)| a.hit.key() == b.hit.key());
        let separate_objects = two.is_some_and(|(a, b)| a.hit.object != b.hit.object);
        if assembly && (same_mesh || g.wrong_feature || separate_objects) {
            im.separator();
            if same_mesh {
                im.coloured(&self.tr("Warning: please select two different meshes."), WARNING);
            }
            if g.wrong_feature {
                let tip = if g.assembly_mode == 0 {
                    "Warning: please select Plane's feature."
                } else {
                    "Warning: please select Point's or Circle's feature."
                };
                im.coloured(&self.tr(tip), WARNING);
            }
            if separate_objects {
                let tip = self.tr("It is recommended to assemble objects first,\nbecause they are restricted to the bed\nand only parts can be lifted.");
                im.wrapped(&format!("{}: {tip}", self.tr("Warning")), f32::INFINITY, WARNING);
            }
        }
        if let Some(edit) = edit {
            match self.editor.edit(|scene| g.apply_assembly(scene, edit, true).map(|_| ())) {
                Ok(()) => {
                    g.picks[1].follow(&self.editor.scene);
                    self.view = None;
                    im.ui.ctx().request_repaint();
                }
                Err(e) => self.message = e,
            }
        }
        close
    }
}
#[test]
fn measure_rows_replay() {
    let path =
        std::env::var_os("ORCA_MEASURE_ROWS").unwrap_or_else(|| "../../oracle/edit/measure_rows_expected.txt".into());
    let cases = std::fs::read_to_string(path).unwrap();
    assert!(!cases.is_empty());
    for row in cases.lines() {
        let (input, expected) = row.split_once('\t').unwrap();
        let mut it = input.split_whitespace();
        let units = Units(it.next().unwrap() == "1");
        let p = std::array::from_fn(|_| it.next().unwrap().parse().unwrap());
        let m = measure::measure(measure::Feature::Point([0.; 3]), measure::Feature::Point(p), false).unwrap();
        let rows = units.rows(&m);
        assert_eq!(format!("{}|{}", rows[0].1, rows[1].1), expected, "{row}");
    }
}
#[test]
fn direct_and_perpendicular_are_distinct() {
    let mut result =
        measure::measure(measure::Feature::Point([2., 1., 0.]), measure::Feature::Edge([[0.; 3], [1., 0., 0.]]), false)
            .unwrap();
    let labels = |m: &measure::Measurement| Units(false).rows(m).into_iter().map(|r| r.0).collect::<Vec<_>>();
    assert_eq!(labels(&result)[..2], ["Perpendicular distance", "Direct distance"]);
    result.strict = result.infinite;
    result.xyz = Some([0.; 3]);
    assert_eq!(labels(&result), ["Distance"]);
}
