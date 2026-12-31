//! Editing tools for the prepare canvas. Picks retain the original facet index
//! and both coordinate systems so painting and measurement use the same hit.
use super::*;
use crate::scene::Scene;
use glam::{DQuat, DVec3, Mat4};
use orca_edit::{
    ConnectorKind, Cut, CutSide, Groove,
    measure::{self, Picked},
};
use orca_geometry::{Transformation, assemble_transform};
mod boolean;
mod connectors;
mod contours;
mod cut_panel;
mod plane;
mod readout;
const ERRORS: [f32; 5] = [1e-3, 1e-2, 0.1, 0.5, 1.];
const FLAP: std::ops::RangeInclusive<f32> = 30.0..=120.;
const ANGLE: std::ops::RangeInclusive<f32> = 0.0..=15.;
const COUNT: std::ops::RangeInclusive<usize> = 1..=100;

pub(super) fn tools() -> impl Iterator<Item = (&'static str, &'static str, &'static str, &'static str)> {
    include_str!("gizmo/tools.tsv").lines().map(|row| {
        let mut cells = row.split('\t');
        (cells.next().unwrap(), cells.next().unwrap(), cells.next().unwrap(), cells.next().unwrap_or_default())
    })
}
pub(super) fn window(id: &str) -> bool {
    matches!(id, "gizmo_cut" | "gizmo_mesh_boolean" | "gizmo_measure" | "gizmo_assembly" | "simplify")
}

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub(super) object: usize,
    instance: usize,
    volume: usize,
    face: usize,
    local: [f64; 3],

    world: Transformation,
}

pub(super) fn pick(scene: &Scene, m: Mat4, p: V2) -> Option<Hit> {
    let h = painting::hit(scene, m, p)?;
    let o = &scene.model.objects[h.object];
    let world = o.instances[h.instance].transform.compose(o.volumes[h.volume].transform);
    Some(Hit {
        object: h.object,
        instance: h.instance,
        volume: h.volume,
        face: h.facet,
        world,
        local: world.inverse().transform_point(h.world.as_dvec3().to_array()),
    })
}
struct Selection {
    hit: Hit,
    feature: Picked,
}
#[derive(Default, PartialEq, Clone, Copy)]
enum Joint {
    #[default]
    Plane,
    Groove,
}

struct Joinery {
    mode: Joint,
    /// The connectors are being placed, in a panel of their own.
    editing: bool,
    /// The kind of the next connector.
    kind: ConnectorKind,
    placed: Vec<orca_edit::Connector>,
    groove: Groove,
    /// What the reset buttons of the groove go back to.
    groove_start: Groove,
    /// Which of the placed connectors are selected.
    selected: Vec<bool>,
    /// The connector under the pressed button.
    held: Option<usize>,
    angle: f32,
    snap_space: f32,
    snap_bulge: f32,
    xy: [f64; 2],
    radius: f32,
    height: f32,
    tolerance: f32,
    radial: f32,
    shape: usize,
    tapered: bool,
}
impl Joinery {
    fn new(radius: f32) -> Self {
        let groove = Groove {
            width: 4.,
            depth: 2.,
            flap_angle: 60_f32.to_radians(),
            angle: 0.,
            width_tolerance: 0.1,
            depth_tolerance: 0.1,
            count: 1,
            gap: 10.,
            radius,
        };
        Self {
            mode: Joint::Plane,
            editing: false,
            kind: ConnectorKind::Plug,
            placed: vec![],
            groove,
            groove_start: groove,
            selected: vec![],
            held: None,
            angle: 0.,
            snap_space: 0.3,
            snap_bulge: 0.15,
            xy: [0., 0.],
            radius: 1.25,
            height: 3.,
            tolerance: 0.1,
            radial: 0.,
            shape: 3,
            tapered: false,
        }
    }
    fn perform(&self, mut cut: Cut, o: &mut orca_model::ModelObject) -> Result<Vec<orca_model::ModelObject>, String> {
        let mut dowels = 0;
        let connected = self.mode == Joint::Plane && !self.placed.is_empty();
        if connected {
            cut.as_parts = false;
            cut.upper.keep = true;
            cut.lower.keep = true;
            let pins = self.prepare(o, cut.plane)?;
            dowels = pins.iter().filter(|p| p.kind == ConnectorKind::Dowel).count();
            cut.create_dowels = dowels > 0;
            cut.connector_start = Some(orca_edit::apply_cut_connectors(
                o,
                &pins,
                "Connector",
                self.snap_space,
                self.snap_bulge,
                crate::edit_worker::progress,
            )?);
        }
        if cut.upper.keep && cut.lower.keep && (o.cut_id.is_some() || self.mode != Joint::Plane || connected) {
            let id = o.cut_id.get_or_insert_with(|| orca_model::CutId {
                id: orca_model::ObjectId::allocate(1).0,
                check_sum: 1,
                connectors_cnt: 0,
            });
            id.check_sum = id.check_sum.checked_add(1 + dowels).ok_or("Cut counter overflow")?;
        }
        let parts = if self.mode == Joint::Groove {
            cut.perform_with_groove(o, self.groove, crate::edit_worker::progress)?
        } else {
            cut.perform_with_plane(o, crate::edit_worker::progress)?
        };
        Ok(parts)
    }
}

pub(super) struct Gizmo {
    pub(super) id: &'static str,

    selected: usize,
    joinery: Joinery,
    parts: Option<Box<contours::Parts>>,
    cut: Cut,
    center: [f64; 3],
    angles: [f64; 3],
    drag: Option<(DVec3, DVec3)>,
    /// Where the cut line being drawn with Shift starts.
    line: Option<Pos2>,
    boolean: boolean::Boolean,
    ratio: f32,
    by_count: bool,
    detail: usize,
    max_error: f32,
    units: readout::Units,
    picks: Vec<Selection>,
    points: bool,
    centers: bool,
    offset: f64,
    target: usize,
    volume: usize,
}
impl Gizmo {
    pub(super) fn new(id: &'static str, s: &Scene, selected: usize) -> Option<Self> {
        let o = s.model.objects.get(selected)?;
        let volume = o.volumes.iter().position(|v| v.is_model_part())?;
        let side = CutSide { keep: true, flip: false, place: false };
        Some(Self {
            id,

            selected,
            parts: None,
            joinery: Joinery::new(0.5 * DVec3::from(o.raw_bounding_box()?.size()).length() as f32),
            cut: Cut {
                instance: 0,
                plane: Transformation::default(),
                upper: CutSide { place: true, ..side },
                lower: side,
                as_parts: false,
                keep_paint: true,
                create_dowels: false,
                connector_start: None,
            },
            center: o.raw_bounding_box()?.center(),
            angles: [0.; 3],
            drag: None,
            line: None,
            boolean: Default::default(),
            ratio: 50.,
            by_count: false,
            detail: 2,
            max_error: 1.,
            units: Default::default(),
            picks: vec![],
            points: false,
            centers: false,
            offset: 0.,
            target: o.volumes[volume].mesh.indices().len().div_ceil(2),
            volume,
        })
    }
    /// Delete and Ctrl+A while connectors are placed act on the connectors, not on the object.
    pub(crate) fn connector_key(&mut self, id: &str) -> bool {
        if self.id != "gizmo_cut" || !self.joinery.editing {
            return false;
        }
        match id {
            "delete_selected" => self.joinery.delete_selected(),
            "select_all" => self.joinery.select_all(),
            _ => return false,
        }
        true
    }
    pub(crate) fn restart_measure(&mut self) -> bool {
        if !matches!(self.id, "gizmo_measure" | "gizmo_assembly") {
            return false;
        }
        self.picks.clear();
        true
    }
    pub(super) fn with_zoom(mut self, zoom: f64) -> Self {
        let depth = (16. / zoom) as f32;
        self.joinery.groove.depth = depth.max(1.);
        self.joinery.groove.width = 4. * self.joinery.groove.depth;
        self.joinery.groove_start = self.joinery.groove;
        self
    }
    fn count_by_ratio(&mut self, count: usize) {
        self.target = (count as f32 * (100. - self.ratio) / 100.).round() as usize;
    }
    fn intersects(&self, o: &orca_model::ModelObject) -> bool {
        self.intersects_with_margin(o, 0.)
    }
    fn intersects_with_margin(&self, o: &orca_model::ModelObject, margin: f64) -> bool {
        let Some(bounds) = o.raw_bounding_box() else { return false };
        let inverse = self.cut_plane().inverse();
        let mut above = false;
        let mut below = false;
        for i in 0..8 {
            let corner = std::array::from_fn(|j| if i & (1 << j) == 0 { bounds.min[j] } else { bounds.max[j] });
            let z = inverse.transform_point(corner)[2];
            above |= z > -margin;
            below |= z < margin;
        }
        above && below
    }
    /// Sets the plane along a line drawn over the object (`process_cut_line`).
    fn cut_by_line(&mut self, o: &orca_model::ModelObject, m: Mat4, from: V2, to: V2) {
        let inverse = m.inverse();
        let offset = DVec3::from(o.instances[0].transform.offset());
        let at = |p: V2, z| inverse.project_point3(p.extend(z)).as_dvec3() - offset;
        let (start, line, eye) = (at(from, 0.5), at(to, 0.5) - at(from, 0.5), at(to, 0.5) - at(to, 0.));
        let Some(normal) = line.cross(eye).try_normalize() else { return };
        let Some(bounds) = o.raw_bounding_box().filter(|_| line.length() >= 3.) else { return };
        let middle = DVec3::from(bounds.center());
        let old = (self.center, self.angles);
        let (z, y, x) = glam::DQuat::from_rotation_arc(DVec3::Z, normal).to_euler(glam::EulerRot::ZYX);
        self.angles = [x, y, z].map(f64::to_degrees);
        self.center = (middle + normal * normal.dot(start - middle)).to_array();
        if self.intersects(o) {
            self.parts = None;
        } else {
            (self.center, self.angles) = old;
        }
    }
    fn cut_plane(&self) -> Transformation {
        assemble_transform(self.center, self.angles.map(f64::to_radians), [1.; 3], [1.; 3])
    }
    pub(super) fn apply(&self, s: &mut Scene) -> Result<(), String> {
        let o = &mut s.model.objects[self.selected];
        match self.id {
            "gizmo_cut" => {
                let cut = Cut { plane: self.cut_plane(), ..self.cut };
                let mut parts = if let Some(parts) = self.parts.as_ref().filter(|p| p.valid(self)) {
                    parts.perform(cut, o)?
                } else {
                    self.joinery.perform(cut, o)?
                };
                if parts.is_empty() {
                    return Err("No pieces to keep".into());
                }
                for part in &mut parts {
                    part.ensure_on_bed(false)
                }
                // Plater::apply_cut_object_to_model removes the source and
                // appends the new objects, then synchronizes earlier pieces.
                let updated = o.cut_id.clone();
                s.model.objects.remove(self.selected);
                let first = s.model.objects.len();
                s.selected = (first..first + parts.len()).collect();
                s.model.objects.extend(parts);
                if let Some(id) = updated {
                    for other in &mut s.model.objects {
                        if other.cut_id.as_ref().is_some_and(|old| old.id == id.id) {
                            other.cut_id = Some(id.clone());
                        }
                    }
                }
            }
            "simplify" => {
                orca_edit::simplify(
                    &mut o.volumes[self.volume],
                    if self.by_count { self.target } else { 0 },
                    if self.by_count { f32::MAX } else { self.max_error },
                    self.cut.keep_paint,
                    crate::edit_worker::progress,
                )?;
            }
            "gizmo_mesh_boolean" => self.boolean.apply(o)?,
            "gizmo_assembly" => self.assemble(s)?,
            _ => return Err("Select an edit tool".into()),
        }
        Ok(())
    }
    fn assemble(&self, s: &mut Scene) -> Result<(), String> {
        let [first, second] = self.picks.as_slice() else { return Err("Pick two faces".into()) };
        let key = |p: &Selection| (p.hit.object, p.hit.instance);
        if key(first) == key(second) && first.hit.volume == second.hit.volume {
            return Err("Pick faces on separate parts".into());
        }
        let plane = |p: &Selection| match p.feature {
            Picked::Plane { origin, normal, .. } => Ok((DVec3::from(origin), DVec3::from(normal).normalize())),
            _ => Err("Pick planar faces"),
        };
        let (a, n) = plane(first)?;
        let (b, m) = plane(second)?;
        let q = DQuat::from_rotation_arc(m, -n);
        let mut delta = Transformation::from_linear(glam::DMat3::from_quat(q).transpose().to_cols_array_2d());
        delta.set_offset((a + self.offset * n - q * b).to_array());
        let object = &mut s.model.objects[second.hit.object];
        let inst = &mut object.instances[second.hit.instance];
        if key(first) == key(second) {
            let part = &mut object.volumes[second.hit.volume];
            part.transform = inst.transform.inverse().compose(delta).compose(inst.transform).compose(part.transform);
        } else {
            inst.transform = delta.compose(inst.transform);
        }
        Ok(())
    }
    pub(super) fn draw_picks(&self, painter: &Painter, project: impl Fn([f64; 3]) -> Pos2) {
        let positions: Vec<_> = self.picks.iter().map(|p| project(p.hit.world.transform_point(p.hit.local))).collect();
        for &p in &positions {
            painter.circle_filled(p, 4., Color32::YELLOW);
        }
        if let [a, b] = positions.as_slice() {
            painter.line_segment([*a, *b], Stroke::new(2., Color32::YELLOW));
        }
    }
    pub(super) fn select(&mut self, s: &Scene, h: Hit) -> Result<(), String> {
        let mesh = &s.model.objects[h.object].volumes[h.volume].mesh;
        let feature = if self.points {
            Picked::Point(h.world.transform_point(h.local))
        } else {
            measure::pick(
                &measure::patches(mesh, crate::edit_worker::progress)?,
                h.face,
                h.local,
                h.world,
                self.id == "gizmo_assembly",
            )?
            .ok_or("No feature on this face")?
        };
        if matches!(feature, Picked::Plane{origin,..} if !DVec3::from(origin).is_finite()) {
            return Err("The selected plane has an open boundary".into());
        }
        if self.picks.len() == 2 {
            self.picks.clear()
        }
        self.picks.push(Selection { hit: h, feature });
        Ok(())
    }
    pub(super) fn controls(&mut self, ui: &mut Ui, s: &Scene) -> Result<bool, String> {
        let o = &s.model.objects[self.selected];
        match self.id {
            "simplify" => {
                for (i, v) in o.volumes.iter().enumerate().filter(|(_, v)| v.is_model_part()) {
                    if ui
                        .selectable_value(
                            &mut self.volume,
                            i,
                            format!("{} · {} triangles", i + 1, v.mesh.indices().len()),
                        )
                        .changed()
                    {
                        self.count_by_ratio(v.mesh.indices().len())
                    }
                }
                let count = o.volumes[self.volume].mesh.indices().len();
                ui.label(format!("Triangles   {count}"));
                crate::controls::radio_value(ui, &mut self.by_count, false, "Detail level");
                ui.add_enabled_ui(!self.by_count, |ui| {
                    let text = ["Extra high", "High", "Medium", "Low", "Extra low"][self.detail];
                    if ui.add(Slider::new(&mut self.detail, 0..=4).show_value(false).text(text)).changed() {
                        self.max_error = ERRORS[self.detail];
                    }
                });
                crate::controls::radio_value(ui, &mut self.by_count, true, "Decimate ratio");
                if ui.add_enabled(self.by_count, Slider::new(&mut self.ratio, 0.0..=100.).suffix("%")).changed() {
                    self.count_by_ratio(count);
                }
                if ui
                    .add_enabled(self.by_count, DragValue::new(&mut self.target).range(0..=count).suffix(" triangles"))
                    .changed()
                {
                    self.ratio = 100. * (1. - self.target as f32 / count.max(1) as f32);
                }
                crate::controls::tick(ui, &mut self.cut.keep_paint, "Keep painting");
                return Ok(ui.add_enabled(!self.by_count || self.target < count, Button::new("Apply")).clicked());
            }
            "gizmo_mesh_boolean" => return Ok(self.boolean.controls(ui, o)),
            "gizmo_measure" | "gizmo_assembly" => {
                let assembly = self.id == "gizmo_assembly";
                if assembly {
                    ui.label("Pick two faces on separate parts");
                }
                self.selection_rows(ui, assembly);
                if let [a, b] = self.picks.as_slice() {
                    if !assembly {
                        let result = measure::measure(a.feature.feature(), b.feature.feature(), self.centers)?;
                        self.results(ui, &result);
                    }
                    if assembly {
                        let pose = measure::assembly(a.feature.feature(), b.feature.feature());
                        if let Some(d) = pose.parallel_distance {
                            ui.label(format!("Signed distance   {d:.4} mm"));
                        }
                        if pose.set_parallel {
                            ui.label(format!("Rotation   {:.3}°", pose.angle.to_degrees()));
                        }
                        ui.add(DragValue::new(&mut self.offset).speed(0.1).prefix("Gap ").suffix(" mm"));
                        if ui.button("Align face centers").clicked() {
                            return Ok(true);
                        }
                    }
                }
                if !self.picks.is_empty() && ui.button("Restart selection").clicked() {
                    self.picks.clear()
                }
            }
            _ => return Err("Unknown operation".into()),
        }
        Ok(false)
    }
}

impl App {
    pub(super) fn gizmo_enabled(&self, id: &str) -> bool {
        let s = &self.editor.scene;
        if self.home || self.preview.active || s.calibration.is_some() {
            return false;
        }
        // Without a selection it makes a text on the bed.
        if id == "gizmo_emboss" {
            return true;
        }
        let Some(o) = s.selected.first().and_then(|i| s.model.objects.get(*i)) else { return false };
        let single = s.selected.len() == 1 && o.instances.len() == 1;
        // `Selection::is_single_full_instance`
        let whole = single || s.selected.len() == 1 && o.instances.iter().filter(|c| s.picks(c.id)).count() == 1;
        let volumes = || {
            s.selected
                .iter()
                .map(|&i| {
                    let obj = &s.model.objects[i];
                    obj.volumes.len() * obj.instances.len()
                })
                .sum::<usize>()
        };
        match id {
            "gizmo_move" | "gizmo_rotate" | "gizmo_scale" => true,
            "gizmo_fdm_supports" | "gizmo_seam" | "gizmo_fuzzy_skin" | "gizmo_displacement" => whole,
            "gizmo_flatten" | "gizmo_brim_ears" | "svg" => single,
            "gizmo_cut" => {
                // Simple mode only hides the icon: the key still opens the tool.
                single
                    && !(o.cut_id.is_some()
                        && o.volumes.len() == 1
                        && o.volumes[0].cut_info.as_ref().is_some_and(|c| c.connector_type == 1))
            }
            "gizmo_mmu_segmentation" => {
                whole && self.settings.bundle.as_ref().is_some_and(|b| b.filament_names.len() > 1)
            }
            "gizmo_mesh_boolean" => single && o.volumes.len() > 1,
            "gizmo_measure" => volumes() > 0,
            "gizmo_assembly" => volumes() >= 2,
            "simplify" => s.selected.len() == 1,
            _ => false,
        }
    }
    /// Whether the press was on a connector, or starts a cut line: the view then stays as it is.
    pub(super) fn grab_cut(&mut self, ui: &Ui, r: &Response, m: Mat4) -> bool {
        let Some((_, _, operations::Operation::Window(g))) = &mut self.prepare.operation else { return false };
        if g.id != "gizmo_cut" {
            return false;
        }
        if r.drag_started_by(PointerButton::Primary)
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
            && let Some(o) = self.editor.scene.model.objects.get(g.selected)
        {
            if g.joinery.editing {
                let p = (pos - r.rect.center()) / r.rect.size();
                let offset = DVec3::from(o.instances[0].transform.offset());
                if let Some(xy) = connectors::plane_hit(m, V2::new(2. * p.x, -2. * p.y), offset, g.cut_plane()) {
                    g.joinery.hold(xy);
                }
            } else if ui.input(|i| i.modifiers.shift) {
                g.line = Some(pos);
            }
        }
        g.joinery.held.is_some() || g.line.is_some()
    }
    pub(super) fn gizmo_canvas(&mut self, ui: &mut Ui, r: &Response, m: Mat4) {
        let Some((i, revision, operations::Operation::Window(mut g))) = self.prepare.operation.take() else { return };
        if revision != self.editor.revision || !self.enabled(g.id) || !self.editor.scene.selected.contains(&i) {
            return;
        }
        let had_preview = g.parts.is_some();
        let old_plane = g.cut_plane();
        let rect = r.rect;
        let project = |world: [f64; 3]| {
            let q = m.project_point3(DVec3::from(world).as_vec3());
            rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
        };
        let painter = ui.painter_at(rect);
        if r.clicked()
            && let Some(pos) = r.interact_pointer_pos()
        {
            let p = (pos - rect.center()) / rect.size();
            if let Some(h) = pick(&self.editor.scene, m, V2::new(2. * p.x, -2. * p.y)) {
                let result = if matches!(g.id, "gizmo_measure" | "gizmo_assembly")
                    && self.editor.scene.selected.contains(&h.object)
                {
                    // Shift picks a point instead of the feature under the pointer.
                    g.points = ui.input(|i| i.modifiers.shift);
                    g.select(&self.editor.scene, h)
                } else {
                    if g.id == "gizmo_mesh_boolean" && h.object == i {
                        g.boolean.pick(h.volume);
                    }
                    Ok(())
                };
                // Geometry was already submitted for this frame.
                ui.ctx().request_repaint();
                if let Err(e) = result {
                    self.message = e
                }
            }
        }
        if g.id == "gizmo_cut" {
            if r.secondary_clicked()
                && !g.joinery.editing
                && ui.input(|i| i.modifiers.is_none())
                && let Some(pos) = r.interact_pointer_pos()
            {
                let p = (pos - rect.center()) / rect.size();
                match g.contour_pick(&self.editor.scene, m, V2::new(2. * p.x, -2. * p.y)) {
                    Ok(true) => {
                        self.view = None;
                        ui.ctx().request_repaint();
                    }
                    Ok(false) => (),
                    Err(e) => self.message = e,
                }
            }
            let o = &self.editor.scene.model.objects[g.selected];
            let offset = DVec3::from(o.instances[0].transform.offset());
            let size = DVec3::from(o.raw_bounding_box().unwrap().size()).length() * 0.55;
            let corners = [[-size, -size, 0.], [size, -size, 0.], [size, size, 0.], [-size, size, 0.]]
                .map(|p| project((offset + DVec3::from(g.cut_plane().transform_point(p))).to_array()));
            let ray = |pos: Pos2| {
                let p = (pos - rect.center()) / rect.size();
                V2::new(2. * p.x, -2. * p.y)
            };
            let (shift, alt, pointer, released) = ui.input(|i| {
                (i.modifiers.shift, i.modifiers.alt, i.pointer.interact_pos(), i.pointer.primary_released())
            });
            let plane = g.cut_plane();
            let hit = move |pos| connectors::plane_hit(m, ray(pos), offset, plane);
            if g.joinery.editing {
                if r.dragged_by(PointerButton::Primary)
                    && let Some(xy) = pointer.and_then(hit)
                {
                    g.joinery.drag_held(xy);
                    ui.ctx().request_repaint();
                }
                if r.drag_stopped() {
                    g.joinery.held = None;
                }
                if (r.clicked() || r.secondary_clicked())
                    && let Some(xy) = r.interact_pointer_pos().and_then(hit)
                {
                    if r.clicked() {
                        g.joinery.click(xy, shift, alt);
                    } else {
                        g.joinery.remove_at(xy);
                    }
                    ui.ctx().request_repaint();
                }
            }
            if let (Some(from), Some(to)) = (g.line, pointer) {
                painter.line_segment([from, to], Stroke::new(2., Color32::YELLOW));
                if released {
                    g.cut_by_line(o, m, ray(from), ray(to));
                    g.line = None;
                }
                ui.ctx().request_repaint();
            }
            let invalid = g.joinery.invalid(o, g.cut_plane());
            for (i, c) in g.joinery.placed.iter().enumerate() {
                let outline = connectors::perimeter(c)
                    .map(|p| project((offset + DVec3::from(g.cut_plane().transform_point(p))).to_array()))
                    .collect();
                let colour = if invalid.outside_contour.contains(&i) || invalid.outside_object.contains(&i) {
                    Color32::from_rgb(255, 77, 77)
                } else if g.joinery.selected.get(i) == Some(&true) {
                    Color32::GRAY
                } else {
                    Color32::WHITE
                };
                painter.add(Shape::closed_line(outline, Stroke::new(2., colour)));
            }
            painter.add(Shape::convex_polygon(
                corners.to_vec(),
                Color32::from_white_alpha(48),
                Stroke::new(1.5, Color32::WHITE),
            ));
        }
        g.draw_picks(&painter, project);
        g.units = readout::Units(self.desktop.flag("use_inches"));
        let mut open = !ui.input(|i| i.key_pressed(Key::Escape));
        if !open && g.picks.pop().is_some() {
            open = true;
        }
        let mut apply = false;
        if g.id == "gizmo_cut" {
            let answer = self.cut_panel(ui.ctx(), rect, &mut g);
            apply = answer == Some(true);
            open &= answer != Some(false);
        } else {
            let anchor = self.tool_anchor(rect);
            crate::panel::show(ui.ctx(), "model_gizmo", anchor, rect, |ui| {
                match g.controls(ui, &self.editor.scene) {
                    Ok(value) => apply = value,
                    Err(e) => self.message = e,
                }
                crate::panel::separator(ui);
                let width = ui.min_rect().width().max(180.);
                ui.set_min_width(width);
                ui.horizontal(|ui| {
                    if g.id == "gizmo_measure" {
                        let rows = [
                            ("Left mouse button", "Select"),
                            ("Shift+Left mouse button", "Select point"),
                            ("Delete", "Restart selection"),
                            ("Esc", "Cancel a feature until exit"),
                        ];
                        let rows: Vec<_> = rows.map(|(keys, what)| (self.tr(keys), self.tr(what))).into();
                        let icon = self.icon("toolbar_tooltip");
                        crate::panel::help(ui, icon, &rows);
                    }
                    open &= !crate::panel::right(ui, width, |ui| ui.button(self.tr("Done")).clicked());
                });
            });
        }
        if g.parts.as_ref().is_some_and(|p| !p.valid(&g)) {
            g.parts = None;
        }
        if apply {
            ui.ctx().request_repaint();
            let slow = matches!(g.id, "simplify" | "gizmo_mesh_boolean")
                || (g.id == "gizmo_cut"
                    && (g.joinery.mode != Joint::Plane
                        || !g.joinery.placed.is_empty()
                        || g.parts.is_some()
                        || self.editor.scene.model.objects[i]
                            .volumes
                            .iter()
                            .map(|v| v.mesh.indices().len())
                            .sum::<usize>()
                            > 1000));
            if slow {
                self.view = None;
                self.run_edit(ui.ctx(), move |s| g.apply(s));
                return;
            }
            match self.editor.edit(|s| g.apply(s)) {
                Ok(()) => open = false,
                Err(e) => self.message = e,
            }
        }
        if (had_preview || g.parts.is_some()) && (!open || g.parts.is_none() || old_plane != g.cut_plane()) {
            self.view = None;
            ui.ctx().request_repaint();
        }
        if open {
            self.prepare.operation = Some((i, self.editor.revision, operations::Operation::Window(g)))
        }
    }
}
#[cfg(test)]
mod tests;
