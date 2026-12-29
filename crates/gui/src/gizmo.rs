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
mod plane;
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
    Connector(ConnectorKind),
}

struct Joinery {
    mode: Joint,
    placed: Vec<orca_edit::Connector>,
    groove: Groove,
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
        Self {
            mode: Joint::Plane,
            placed: vec![],
            groove: Groove {
                width: 4.,
                depth: 2.,
                flap_angle: 60_f32.to_radians(),
                angle: 0.,
                width_tolerance: 0.1,
                depth_tolerance: 0.1,
                count: 1,
                gap: 10.,
                radius,
            },
            xy: [0., 0.],
            radius: 1.25,
            height: 3.,
            tolerance: 0.1,
            radial: 0.,
            shape: 3,
            tapered: false,
        }
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (mode, label) in [
                (Joint::Plane, "Planar"),
                (Joint::Groove, "Dovetail"),
                (Joint::Connector(ConnectorKind::Plug), "Plug"),
                (Joint::Connector(ConnectorKind::Dowel), "Dowel"),
                (Joint::Connector(ConnectorKind::Snap), "Snap"),
            ] {
                ui.selectable_value(&mut self.mode, mode, label);
            }
        });
        let dimension = |ui: &mut Ui, label: &str, x: &mut f32| {
            ui.add(DragValue::new(x).speed(0.1).range(0.1..=1000.).prefix(label).suffix(" mm"));
        };
        match self.mode {
            Joint::Plane => (),
            Joint::Groove => {
                let g = &mut self.groove;
                ui.horizontal(|ui| {
                    dimension(ui, "Width ", &mut g.width);
                    dimension(ui, "Depth ", &mut g.depth);
                });
                ui.horizontal(|ui| {
                    ui.add(DragValue::new(&mut g.count).range(COUNT).prefix("Count "));
                    dimension(ui, "Gap ", &mut g.gap);
                });
                ui.horizontal(|ui| {
                    let mut angle = g.flap_angle.to_degrees();
                    if ui.add(DragValue::new(&mut angle).range(FLAP).suffix("°").prefix("Flap Angle ")).changed() {
                        g.flap_angle = angle.to_radians()
                    }
                    let mut angle = g.angle.to_degrees();
                    if ui.add(DragValue::new(&mut angle).range(ANGLE).suffix("°").prefix("Groove Angle ")).changed() {
                        g.angle = angle.to_radians()
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        DragValue::new(&mut g.width_tolerance)
                            .range(0.0..=g.width * 0.5)
                            .speed(0.01)
                            .prefix("Clearance ")
                            .suffix(" mm"),
                    );
                    g.depth_tolerance = g.width_tolerance.min(g.depth * 0.5);
                });
            }
            Joint::Connector(kind) => {
                ui.horizontal(|ui| {
                    ui.label(format!("Connector {}", self.placed.len() + 1));
                    if ui.button("Add connector").clicked() {
                        self.add_pin(kind);
                    }
                    if ui.add_enabled(!self.placed.is_empty(), Button::new("Remove previous")).clicked() {
                        self.placed.pop();
                    }
                    if ui.button("Remove all").clicked() {
                        self.placed.clear();
                        self.mode = Joint::Plane;
                    }
                });
                if kind != ConnectorKind::Snap {
                    ui.horizontal(|ui| {
                        for (i, name) in ["Triangle", "Square", "Hexagon", "Circle"].into_iter().enumerate() {
                            ui.selectable_value(&mut self.shape, i, name);
                        }
                    });
                }
                ui.horizontal(|ui| {
                    if kind == ConnectorKind::Plug {
                        ui.checkbox(&mut self.tapered, "Frustum");
                    }
                    ui.add(
                        DragValue::new(&mut self.radial)
                            .range(0.0..=10.)
                            .speed(0.01)
                            .prefix("Radius tolerance ")
                            .suffix(" mm"),
                    );
                });
                ui.horizontal(|ui| {
                    for (i, label) in ["Offset X ", "Y "].iter().enumerate() {
                        ui.add(DragValue::new(&mut self.xy[i]).speed(0.1).prefix(*label).suffix(" mm"));
                    }
                });
                ui.horizontal(|ui| {
                    dimension(ui, "Radius ", &mut self.radius);
                    dimension(ui, "Depth ", &mut self.height);
                    ui.add(
                        DragValue::new(&mut self.tolerance).range(0.0..=10.).speed(0.01).prefix("Fit ").suffix(" mm"),
                    );
                });
            }
        }
    }
    fn perform(&self, mut cut: Cut, o: &mut orca_model::ModelObject) -> Result<Vec<orca_model::ModelObject>, String> {
        let mut dowels = 0;
        if let Joint::Connector(kind) = self.mode {
            cut.as_parts = false;
            cut.upper.keep = true;
            cut.lower.keep = true;
            let pins = self.prepare(kind, o, cut.plane)?;
            dowels = pins.iter().filter(|p| p.kind == ConnectorKind::Dowel).count();
            cut.create_dowels = dowels > 0;
            cut.connector_start =
                Some(orca_edit::apply_cut_connectors(o, &pins, "Connector", 0.3, 0.15, crate::edit_worker::progress)?);
        }
        if cut.upper.keep && cut.lower.keep && (o.cut_id.is_some() || self.mode != Joint::Plane) {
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
    boolean: boolean::Boolean,
    ratio: f32,
    by_count: bool,
    detail: usize,
    max_error: f32,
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
            boolean: Default::default(),
            ratio: 50.,
            by_count: false,
            detail: 2,
            max_error: 1.,
            picks: vec![],
            points: false,
            centers: false,
            offset: 0.,
            target: o.volumes[volume].mesh.indices().len().div_ceil(2),
            volume,
        })
    }
    pub(super) fn with_zoom(mut self, zoom: f64) -> Self {
        let depth = (16. / zoom) as f32;
        self.joinery.groove.depth = depth.max(1.);
        self.joinery.groove.width = 4. * self.joinery.groove.depth;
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
            "gizmo_cut" => {
                self.joinery.controls(ui);
                ui.horizontal(|ui| {
                    if ui.button("Flip cut plane").clicked() {
                        self.flip_plane();
                    }
                    if ui.button("Reset cutting plane").clicked()
                        && let Some(bounds) = o.raw_bounding_box()
                    {
                        self.reset_plane(bounds.center());
                    }
                });
                if self.joinery.mode == Joint::Plane && !self.cut.as_parts {
                    ui.label("Right-click a part to switch sides");
                    if self.parts.is_some() && ui.button("Reset parts").clicked() {
                        self.parts = None;
                    }
                }
                let connected = matches!(self.joinery.mode, Joint::Connector(_));
                if connected {
                    self.cut.upper.keep = true;
                    self.cut.lower.keep = true;
                    self.cut.as_parts = false;
                }
                for i in 0..3 {
                    ui.horizontal(|ui| {
                        ui.label(["X", "Y", "Z"][i]);
                        ui.add(DragValue::new(&mut self.center[i]).speed(0.1).suffix(" mm"));
                        ui.add(DragValue::new(&mut self.angles[i]).speed(0.5).suffix("°"));
                    });
                }
                for (name, side) in [("Upper part", &mut self.cut.upper), ("Lower part", &mut self.cut.lower)] {
                    ui.horizontal(|ui| {
                        ui.label(name);
                        ui.add_enabled(!connected && !self.cut.as_parts, Checkbox::new(&mut side.keep, "Keep"));
                        ui.add_enabled_ui(side.keep && !self.cut.as_parts, |ui| {
                            if ui.checkbox(&mut side.place, "Place on cut").changed() {
                                side.flip = false
                            }
                            if ui.checkbox(&mut side.flip, "Flip").changed() {
                                side.place = false
                            }
                        });
                    });
                }
                if self.joinery.mode != Joint::Plane {
                    self.cut.as_parts = false;
                }
                if ui
                    .add_enabled(
                        self.joinery.mode == Joint::Plane,
                        Checkbox::new(&mut self.cut.as_parts, "Cut to parts"),
                    )
                    .changed()
                    && self.cut.as_parts
                {
                    self.cut.upper = CutSide { keep: true, place: false, flip: false };
                    self.cut.lower = self.cut.upper;
                }
                ui.checkbox(&mut self.cut.keep_paint, "Keep painting");
                return Ok(ui
                    .add_enabled(
                        self.parts.as_ref().is_none_or(|p| p.both_sides())
                            && self.intersects(o)
                            && if self.cut.as_parts {
                                self.cut.upper.keep && self.cut.lower.keep
                            } else {
                                self.cut.upper.keep || self.cut.lower.keep
                            },
                        Button::new("Perform cut"),
                    )
                    .clicked());
            }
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
                ui.radio_value(&mut self.by_count, false, "Detail level");
                ui.add_enabled_ui(!self.by_count, |ui| {
                    let text = ["Extra high", "High", "Medium", "Low", "Extra low"][self.detail];
                    if ui.add(Slider::new(&mut self.detail, 0..=4).show_value(false).text(text)).changed() {
                        self.max_error = ERRORS[self.detail];
                    }
                });
                ui.radio_value(&mut self.by_count, true, "Decimate ratio");
                if ui.add_enabled(self.by_count, Slider::new(&mut self.ratio, 0.0..=100.).suffix("%")).changed() {
                    self.count_by_ratio(count);
                }
                if ui
                    .add_enabled(self.by_count, DragValue::new(&mut self.target).range(0..=count).suffix(" triangles"))
                    .changed()
                {
                    self.ratio = 100. * (1. - self.target as f32 / count.max(1) as f32);
                }
                ui.checkbox(&mut self.cut.keep_paint, "Keep painting");
                return Ok(ui.add_enabled(!self.by_count || self.target < count, Button::new("Apply")).clicked());
            }
            "gizmo_mesh_boolean" => return Ok(self.boolean.controls(ui, o)),
            "gizmo_measure" | "gizmo_assembly" => {
                let assembly = self.id == "gizmo_assembly";
                if !assembly {
                    if ui.checkbox(&mut self.points, "Pick points").changed() {
                        self.picks.clear()
                    }
                    ui.checkbox(&mut self.centers, "Use centers");
                }
                ui.label(if assembly { "Pick two faces on separate parts" } else { "Pick two features" });
                for (i, p) in self.picks.iter().enumerate() {
                    let kind = match p.feature {
                        Picked::Plane { .. } => "Plane",
                        Picked::Point(_) => "Point",
                        Picked::Edge(..) => "Edge",
                        Picked::Circle { .. } => "Circle",
                    };
                    ui.label(format!("{}   {kind}", i + 1));
                }
                if let [a, b] = self.picks.as_slice() {
                    let result = measure::measure(a.feature.feature(), b.feature.feature(), self.centers)?;
                    if let Some(d) = result.strict.or(result.infinite) {
                        ui.label(format!("Distance   {:.4} mm", d.length));
                    }
                    if let Some(xyz) = result.xyz {
                        ui.label(format!("XYZ   {:.3}   {:.3}   {:.3} mm", xyz[0], xyz[1], xyz[2]));
                    }
                    if let Some(angle) = result.angle {
                        ui.label(format!("Angle   {:.3}°", angle.radians.to_degrees()));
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
                if ui.button("Reset").clicked() {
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
        if self.home || self.preview.active || s.calibration.is_some() || s.selected.is_empty() {
            return false;
        }
        let Some(o) = s.selected.first().and_then(|i| s.model.objects.get(*i)) else { return false };
        let single = s.selected.len() == 1 && o.instances.len() == 1;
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
            "gizmo_flatten" | "gizmo_brim_ears" | "gizmo_fdm_supports" | "gizmo_seam" | "gizmo_fuzzy_skin"
            | "gizmo_displacement" | "gizmo_emboss" | "svg" => single,
            "gizmo_cut" => {
                single
                    && self.settings.mode != orca_config::defs::Mode::Simple
                    && !(o.cut_id.is_some()
                        && o.volumes.len() == 1
                        && o.volumes[0].cut_info.as_ref().is_some_and(|c| c.connector_type == 1))
            }
            "gizmo_mmu_segmentation" => {
                single && self.settings.bundle.as_ref().is_some_and(|b| b.filament_names.len() > 1)
            }
            "gizmo_mesh_boolean" => single && o.volumes.len() > 1,
            "gizmo_measure" => volumes() > 0,
            "gizmo_assembly" => volumes() >= 2,
            "simplify" => s.selected.len() == 1,
            _ => false,
        }
    }
    pub(super) fn gizmo_toolbar(&mut self, ui: &mut Ui) {
        for (id, name, icon, key) in tools().filter(|t| {
            matches!(
                t.0,
                "gizmo_move"
                    | "gizmo_rotate"
                    | "gizmo_scale"
                    | "gizmo_flatten"
                    | "gizmo_cut"
                    | "gizmo_mesh_boolean"
                    | "gizmo_fdm_supports"
                    | "gizmo_seam"
                    | "gizmo_fuzzy_skin"
                    | "gizmo_mmu_segmentation"
                    | "gizmo_displacement"
                    | "gizmo_emboss"
                    | "svg"
                    | "gizmo_measure"
                    | "gizmo_assembly"
                    | "gizmo_brim_ears"
            )
        }) {
            let image = if self.dark {
                self.icon(&format!("{icon}_dark")).or_else(|| self.icon(icon))
            } else {
                self.icon(icon)
            };
            let text = self.tr(name);
            let label = (image.is_none() || matches!(id, "gizmo_move" | "gizmo_rotate" | "gizmo_scale"))
                .then(|| text.clone().into());
            let active = self.prepare.window().is_some_and(|g| g.id == id);
            let b = Button::opt_image_and_text(image, label).min_size(vec2(0., 32.)).selected(active);
            if ui
                .add_enabled(self.enabled(id), b)
                .on_hover_text(if key.is_empty() { text } else { format!("{text} [{key}]") })
                .clicked()
            {
                self.action(id, ui.ctx())
            }
        }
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
            if let Joint::Connector(kind) = g.joinery.mode {
                if r.clicked()
                    && let Some(pos) = r.interact_pointer_pos()
                {
                    let p = (pos - rect.center()) / rect.size();
                    if let Some(xy) = connectors::plane_hit(m, V2::new(2. * p.x, -2. * p.y), offset, g.cut_plane()) {
                        g.joinery.xy = xy;
                        ui.ctx().request_repaint();
                    }
                }
                for c in g.joinery.pins(kind) {
                    let outline = connectors::perimeter(&c)
                        .map(|p| project((offset + DVec3::from(g.cut_plane().transform_point(p))).to_array()))
                        .collect();
                    painter.add(Shape::closed_line(outline, Stroke::new(2., Color32::YELLOW)));
                }
            }
            painter.add(Shape::convex_polygon(
                corners.to_vec(),
                Color32::from_white_alpha(48),
                Stroke::new(1.5, Color32::WHITE),
            ));
        }
        g.draw_picks(&painter, project);
        let mut open = !ui.input(|i| i.key_pressed(Key::Escape));
        let title = tools().find(|t| t.0 == g.id).unwrap().1;
        let mut apply = false;
        Window::new(self.tr(title))
            .id(Id::new("model_gizmo"))
            .open(&mut open)
            .default_pos(rect.left_top() + vec2(8., 8.))
            .resizable(false)
            .show(ui.ctx(), |ui| match g.controls(ui, &self.editor.scene) {
                Ok(value) => apply = value,
                Err(e) => self.message = e,
            });
        if g.parts.as_ref().is_some_and(|p| !p.valid(&g)) {
            g.parts = None;
        }
        if apply {
            ui.ctx().request_repaint();
            let slow = matches!(g.id, "simplify" | "gizmo_mesh_boolean")
                || (g.id == "gizmo_cut"
                    && (g.joinery.mode != Joint::Plane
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
