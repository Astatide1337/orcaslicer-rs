//! Editing tools for the prepare canvas. Picks retain the original facet index
//! and both coordinate systems so painting and measurement use the same hit.
use super::*;
use crate::scene::Scene;
use glam::{DQuat, DVec3, Mat4};
use orca_edit::{
    ConnectorKind, Cut, CutSide, Groove, PaintChannel, PaintStroke, PaintTool, emboss,
    measure::{self, Picked},
};
use orca_geometry::{Transformation, assemble_transform};
use orca_model::ModelVolumeType;

pub(super) const TOOLS: &[(&str, &str)] = &[
    ("gizmo_cut", "Cut"),
    ("gizmo_fdm_supports", "Support painting"),
    ("gizmo_seam", "Seam painting"),
    ("gizmo_fuzzy_skin", "Fuzzy skin painting"),
    ("gizmo_mmu_segmentation", "Color painting"),
    ("gizmo_emboss", "Text / SVG"),
    ("gizmo_measure", "Measure"),
    ("gizmo_assembly", "Assemble"),
    ("simplify", "Simplify"),
];

#[derive(Clone, Copy)]
struct Hit {
    object: usize,
    instance: usize,
    volume: usize,
    face: usize,
    local: [f64; 3],
    eye: [f64; 3],
    world: Transformation,
}

fn pick(scene: &Scene, m: Mat4, p: V2) -> Option<Hit> {
    let inv = m.as_dmat4().inverse();
    let ray = |z| inv.project_point3(p.as_dvec2().extend(z));
    // The perspective camera maps depth 1 to infinity. Unproject the
    // midpoint of the depth range and extend the ray past it instead.
    let mut nearest = if m.row(3).truncate() == Vec3::ZERO { 2. } else { f64::INFINITY };
    let mut result = None;
    for (object, o) in scene.model.objects.iter().enumerate() {
        for (instance, inst) in o.instances.iter().enumerate() {
            for (volume, v) in o.volumes.iter().enumerate().filter(|(_, v)| v.is_model_part()) {
                let world = inst.transform.compose(v.transform);
                let local = |z| DVec3::from(world.inverse().transform_point(ray(z).to_array()));
                let eye = local(0.);
                let dir = local(0.5) - eye;
                for (face, indices) in v.mesh.indices().iter().enumerate() {
                    let [a, b, c] = indices.map(|i| Vec3::from(v.mesh.vertices()[i]).as_dvec3());
                    let (u, w) = (b - a, c - a);
                    let q = dir.cross(w);
                    let d = u.dot(q);
                    if d == 0. {
                        continue;
                    }
                    let s = (eye - a).dot(q) / d;
                    if !(0.0..=1.).contains(&s) {
                        continue;
                    }
                    let r = (eye - a).cross(u);
                    let t = dir.dot(r) / d;
                    if t < 0. || s + t > 1. {
                        continue;
                    }
                    let depth = w.dot(r) / d;
                    if (0.0..nearest).contains(&depth) {
                        nearest = depth;
                        result = Some(Hit {
                            object,
                            instance,
                            volume,
                            face,
                            local: (eye + dir * depth).to_array(),
                            eye: eye.to_array(),
                            world,
                        });
                    }
                }
            }
        }
    }
    result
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
    groove: Groove,
    xy: [f64; 2],
    radius: f32,
    height: f32,
    tolerance: f32,
}
impl Joinery {
    fn new(radius: f32) -> Self {
        Self {
            mode: Joint::Plane,
            groove: Groove {
                width: 4.,
                depth: 2.,
                flap_angle: 60_f32.to_radians(),
                angle: 0.,
                width_tolerance: 0.1,
                depth_tolerance: 0.1,
                count: 1,
                gap: 2.,
                radius,
            },
            xy: [0., 0.],
            radius: 1.5,
            height: 3.,
            tolerance: 0.1,
        }
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (mode, label) in [
                (Joint::Plane, "Plane"),
                (Joint::Groove, "Groove"),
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
                    ui.add(DragValue::new(&mut g.count).range(1..=32).prefix("Count "));
                    dimension(ui, "Gap ", &mut g.gap);
                });
                ui.horizontal(|ui| {
                    let mut angle = g.flap_angle.to_degrees();
                    if ui.add(DragValue::new(&mut angle).range(1.0..=90.).suffix("°").prefix("Flap ")).changed() {
                        g.flap_angle = angle.to_radians()
                    }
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
            Joint::Connector(_) => {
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
            cut.create_dowels = kind == ConnectorKind::Dowel;
            dowels = usize::from(cut.create_dowels);
            let [x, y] = self.xy;
            let z = if cut.create_dowels { 0. } else { 0.5 * f64::from(self.height) };
            let c = orca_edit::Connector {
                kind,
                style: orca_edit::ConnectorStyle::Prism,
                shape: orca_edit::ConnectorShape::Circle,
                position: cut.plane.transform_point([x, y, z]),
                rotation: cut.plane.without_offset(),
                radius: self.radius,
                height: if cut.create_dowels { self.height * 2. } else { self.height },
                radius_tolerance: self.tolerance,
                height_tolerance: self.tolerance,
                z_angle: 0.,
            };
            cut.connector_start = Some(orca_edit::apply_cut_connectors(o, &[c], "Connector", 0.2, 0.15, |_, _| true)?);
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
            cut.perform_with_groove(o, self.groove, |_, _| true)?
        } else {
            cut.perform_with_plane(o, |_, _| true)?
        };
        Ok(parts)
    }
}

pub(super) struct Gizmo {
    id: &'static str,
    revision: u64,
    selected: usize,
    joinery: Joinery,
    cut: Cut,
    center: [f64; 3],
    angles: [f64; 3],
    brush: usize,
    radius: f32,
    angle: f32,
    overhang: f32,
    split: bool,
    state: u8,
    previous: Option<Hit>,
    text: String,
    font: PathBuf,
    svg: Option<PathBuf>,
    size: f32,
    depth: f64,
    engrave: bool,
    picks: Vec<Selection>,
    points: bool,
    centers: bool,
    offset: f64,
    target: usize,
    volume: usize,
}
impl Gizmo {
    fn new(id: &'static str, e: &Editor, root: &Path) -> Option<Self> {
        let selected = *e.scene.selected.first()?;
        let o = e.scene.model.objects.get(selected)?;
        let volume = o.volumes.iter().position(|v| v.is_model_part())?;
        let side = CutSide { keep: true, flip: false, place: false };
        Some(Self {
            id,
            revision: e.revision,
            selected,
            joinery: Joinery::new(0.5 * DVec3::from(o.raw_bounding_box()?.size()).length() as f32),
            cut: Cut {
                instance: 0,
                plane: Transformation::default(),
                upper: side,
                lower: side,
                as_parts: false,
                keep_paint: true,
                create_dowels: false,
                connector_start: None,
            },
            center: o.raw_bounding_box()?.center(),
            angles: [0.; 3],
            brush: 0,
            radius: 2.,
            angle: 30.,
            overhang: 0.,
            split: true,
            state: 1,
            previous: None,
            text: "Text".into(),
            font: root.join("fonts/Sarabun-Medium.ttf"),
            svg: None,
            size: 10.,
            depth: 1.,
            engrave: false,
            picks: vec![],
            points: false,
            centers: false,
            offset: 0.,
            target: (o.volumes[volume].mesh.indices().len() / 2).max(4),
            volume,
        })
    }
    pub(super) fn channel(&self) -> Option<PaintChannel> {
        match self.id {
            "gizmo_fdm_supports" => Some(PaintChannel::Support),
            "gizmo_seam" => Some(PaintChannel::Seam),
            "gizmo_mmu_segmentation" => Some(PaintChannel::Colour),
            "gizmo_fuzzy_skin" => Some(PaintChannel::FuzzySkin),
            _ => None,
        }
    }
    pub(super) fn brush_key(&mut self, key: Key) -> bool {
        if self.channel().is_none() {
            return false;
        }
        self.brush = match key {
            Key::S => 0,
            Key::C => 1,
            Key::H => 2,
            Key::F => 4,
            Key::G => 5,
            Key::T => 6,
            _ => return false,
        };
        self.previous = None;
        true
    }
    fn cut_plane(&self) -> Transformation {
        assemble_transform(self.center, self.angles.map(f64::to_radians), [1.; 3], [1.; 3])
    }
    fn apply(&self, s: &mut Scene) -> Result<(), String> {
        let o = &mut s.model.objects[self.selected];
        match self.id {
            "gizmo_cut" => {
                let mut parts = self.joinery.perform(Cut { plane: self.cut_plane(), ..self.cut }, o)?;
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
                    self.target,
                    f32::MAX,
                    self.cut.keep_paint,
                    |_, _| true,
                )?;
            }
            "gizmo_emboss" => {
                let (shapes, scale) = if let Some(path) = &self.svg {
                    let data = std::fs::read(path).map_err(|e| e.to_string())?;
                    (orca_geometry::union_ex(&emboss::svg_polygons(&data, 1000., 0.1, |_| true)?), 25.4 / 96000.)
                } else {
                    let data = std::fs::read(&self.font).map_err(|e| e.to_string())?;
                    let em = ttf_parser::Face::parse(&data, 0).map_err(|_| "Invalid font")?.units_per_em();
                    let glyphs = emboss::text_shapes(&data, &self.text, self.size, 0, |_, _| true)?;
                    let shapes: Vec<_> = glyphs.into_iter().flat_map(|g| g.shape).collect();
                    (orca_geometry::union_ex(&shapes), f64::from(self.size) / f64::from(em) / 1000.)
                };
                if shapes.is_empty() {
                    return Err("No filled outlines".into());
                }
                let bounds = o.raw_mesh_bounding_box();
                let matrix = Transformation::from_linear([[scale, 0., 0.], [0., scale, 0.], [0., 0., 1.]]);
                let mesh = emboss::polygons_to_model(&shapes, matrix, [0., 0., self.depth + 0.01], |_, _| true)?;
                let mut center = bounds.center();
                center[2] = bounds.max[2] + if self.engrave { -self.depth } else { -0.01 };
                let v = o.add_volume(
                    mesh,
                    if self.engrave { ModelVolumeType::NegativeVolume } else { ModelVolumeType::ModelPart },
                );
                center[2] -= f64::from(v.mesh.bounds().0[2]);
                v.transform.set_offset(center);
                v.name = self.svg.as_ref().map_or_else(|| self.text.clone(), |p| p.display().to_string());
            }
            "gizmo_assembly" => self.assemble(s)?,
            _ => return Err("Select an edit tool".into()),
        }
        Ok(())
    }
    fn assemble(&self, s: &mut Scene) -> Result<(), String> {
        let [first, second] = self.picks.as_slice() else { return Err("Pick two faces".into()) };
        let key = |p: &Selection| (p.hit.object, p.hit.instance);
        if key(first) == key(second) {
            return Err("Pick faces on separate instances".into());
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
        let inst = &mut s.model.objects[second.hit.object].instances[second.hit.instance];
        inst.transform = delta.compose(inst.transform);
        Ok(())
    }
    fn select(&mut self, s: &Scene, h: Hit) -> Result<(), String> {
        let mesh = &s.model.objects[h.object].volumes[h.volume].mesh;
        let feature = if self.points {
            Picked::Point(h.world.transform_point(h.local))
        } else {
            measure::pick(&measure::patches(mesh, |_, _| true)?, h.face, h.local, h.world, self.id == "gizmo_assembly")?
                .ok_or("No feature on this face")?
        };
        if self.picks.len() == 2 {
            self.picks.clear()
        }
        self.picks.push(Selection { hit: h, feature });
        Ok(())
    }
    fn paint(&mut self, e: &mut Editor, h: Hit, channel: PaintChannel, erase: bool, drag: bool) -> Result<(), String> {
        if h.object != self.selected {
            return Err("Pick the selected object".into());
        }
        let radius = self.radius;
        let end = h.local.map(|x| x as f32);
        let previous = self.previous.filter(|p| p.volume == h.volume && p.instance == h.instance && drag);
        let tool = match (self.brush, previous.is_some()) {
            (0, true) => PaintTool::Capsule3D { radius, end },
            (1, true) => PaintTool::Capsule2D { radius, end },
            (0, false) => PaintTool::Sphere(radius),
            (1, false) => PaintTool::Circle(radius),
            (2, _) => PaintTool::HeightRange { z: h.world.transform_point(h.local)[2] as f32, height: radius },
            (3, _) => PaintTool::SmartFill(self.angle),
            (4, _) => PaintTool::Bucket { angle: self.angle, propagate: true },
            (6, _) => PaintTool::Bucket { angle: 0., propagate: false },
            _ => PaintTool::GapFill(radius),
        };
        let start = if self.brush < 2 { previous.unwrap_or(h) } else { h };
        let stroke = PaintStroke {
            tool,
            hit: start.local.map(|x| x as f32),
            eye: start.eye.map(|x| x as f32),
            facet: start.face,
            transform: h.world,
            clip: None,
            state: if erase { 0 } else { self.state },
            split: self.split,
            partial: false,
            highlight_degrees: self.overhang,
            up: [0., 0., 1.],
        };
        e.edit_drag(drag, |s| {
            orca_edit::paint(&mut s.model.objects[h.object].volumes[h.volume], channel, stroke, |_, _| true)
                .map_err(str::to_owned)
        })?;
        self.previous = drag.then_some(h);
        self.revision = e.revision;
        Ok(())
    }
    fn controls(&mut self, ui: &mut Ui, s: &Scene) -> Result<bool, String> {
        let o = &s.model.objects[self.selected];
        match self.id {
            "gizmo_cut" => {
                self.joinery.controls(ui);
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
                for (name, side) in [("Upper", &mut self.cut.upper), ("Lower", &mut self.cut.lower)] {
                    ui.horizontal(|ui| {
                        ui.add_enabled(!connected, Checkbox::new(&mut side.keep, name));
                        ui.add_enabled_ui(side.keep && !self.cut.as_parts, |ui| {
                            ui.checkbox(&mut side.place, "Place on cut");
                            ui.checkbox(&mut side.flip, "Flip");
                        });
                    });
                }
                ui.add_enabled(!connected, Checkbox::new(&mut self.cut.as_parts, "Cut to parts"));
                ui.checkbox(&mut self.cut.keep_paint, "Keep painting");
                return Ok(ui
                    .add_enabled(
                        if self.cut.as_parts {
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
                        self.target = (v.mesh.indices().len() / 2).max(4)
                    }
                }
                let count = o.volumes[self.volume].mesh.indices().len();
                ui.add(Slider::new(&mut self.target, 4..=count.max(4)).text("Triangles"));
                ui.checkbox(&mut self.cut.keep_paint, "Keep painting");
                return Ok(ui.add_enabled(self.target < count, Button::new("Simplify")).clicked());
            }
            "gizmo_emboss" => {
                if let Some(path) = &self.svg {
                    ui.label(path.file_name().unwrap_or_default().to_string_lossy());
                    if ui.button("Use text").clicked() {
                        self.svg = None
                    }
                } else {
                    ui.text_edit_singleline(&mut self.text);
                    if ui.button(self.font.file_name().unwrap_or_default().to_string_lossy()).clicked()
                        && let Some(p) = dialog::pick("*.ttf *.TTF")?
                    {
                        self.font = p
                    }
                    ui.add(DragValue::new(&mut self.size).range(0.1..=500.).prefix("Size ").suffix(" mm"));
                }
                if ui.button("Load SVG…").clicked()
                    && let Some(p) = dialog::pick("*.svg *.SVG")?
                {
                    self.svg = Some(p)
                }
                ui.add(DragValue::new(&mut self.depth).range(0.01..=100.).speed(0.1).prefix("Depth ").suffix(" mm"));
                ui.checkbox(&mut self.engrave, "Engrave");
                return Ok(ui.button("Apply").clicked());
            }
            "gizmo_measure" | "gizmo_assembly" => {
                let assembly = self.id == "gizmo_assembly";
                if !assembly {
                    if ui.checkbox(&mut self.points, "Pick points").changed() {
                        self.picks.clear()
                    }
                    ui.checkbox(&mut self.centers, "Use centers");
                }
                ui.label(if assembly { "Pick two faces on separate instances" } else { "Pick two features" });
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
            _ => {
                for (i, label) in
                    ["Sphere", "Circle", "Height range", "Smart fill", "Bucket fill", "Gap fill", "Triangle"]
                        .iter()
                        .enumerate()
                {
                    ui.radio_value(&mut self.brush, i, *label);
                }
                if matches!(self.brush, 3 | 4) {
                    ui.add(Slider::new(&mut self.angle, 0.0..=90.).suffix("°").text("Angle"));
                } else if self.brush != 6 {
                    ui.add(
                        Slider::new(&mut self.radius, 0.1..=50.)
                            .suffix(" mm")
                            .text(["Radius", "Radius", "Height", "", "", "Gap"][self.brush]),
                    );
                }
                if self.brush <= 2 {
                    ui.checkbox(&mut self.split, "Split triangles");
                }
                if matches!(self.channel(), Some(PaintChannel::Support)) && self.brush <= 3 {
                    ui.add(Slider::new(&mut self.overhang, 0.0..=90.).suffix("°").text("Overhangs only"));
                }
                if matches!(self.channel(), Some(PaintChannel::Colour)) {
                    ui.add(DragValue::new(&mut self.state).range(1..=32).prefix("Filament "));
                } else if !matches!(self.channel(), Some(PaintChannel::FuzzySkin)) {
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.state, 1, "Enforce");
                        ui.radio_value(&mut self.state, 2, "Block");
                    });
                }
                ui.label("Left to paint · Right to erase");
            }
        }
        Ok(false)
    }
}

impl App {
    pub(super) fn toggle_gizmo(&mut self, id: &'static str) {
        self.gizmo = if self.gizmo.as_ref().is_some_and(|g| g.id == id) {
            None
        } else {
            Gizmo::new(id, &self.editor, &self.root)
        };
        self.view = None;
    }
    pub(super) fn gizmo_canvas(&mut self, ui: &mut Ui, r: &Response, m: Mat4) {
        let Some(mut g) = self.gizmo.take() else { return };
        let rect = r.rect;
        let project = |world: [f64; 3]| {
            let q = m.project_point3(DVec3::from(world).as_vec3());
            rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
        };
        let painter = ui.painter_at(rect);
        let channel = g.channel();
        let drag = r.dragged_by(PointerButton::Primary) || r.dragged_by(PointerButton::Secondary);
        if !drag {
            g.previous = None
        }
        if (r.clicked() || r.secondary_clicked() || drag && channel.is_some())
            && let Some(pos) = r.interact_pointer_pos()
        {
            let p = (pos - rect.center()) / rect.size();
            if let Some(h) = pick(&self.editor.scene, m, V2::new(2. * p.x, -2. * p.y)) {
                let result = if let Some(channel) = channel {
                    g.paint(
                        &mut self.editor,
                        h,
                        channel,
                        r.secondary_clicked() || r.dragged_by(PointerButton::Secondary),
                        drag,
                    )
                } else if matches!(g.id, "gizmo_measure" | "gizmo_assembly") {
                    g.select(&self.editor.scene, h)
                } else {
                    Ok(())
                };
                // Geometry was already submitted for this frame.
                ui.ctx().request_repaint();
                if let Err(e) = result {
                    self.message = e
                }
            } else {
                g.previous = None
            }
        }
        if g.id == "gizmo_cut" {
            let o = &self.editor.scene.model.objects[g.selected];
            let offset = DVec3::from(o.instances[0].transform.offset());
            let size = DVec3::from(o.raw_bounding_box().unwrap().size()).length() * 0.55;
            let corners = [[-size, -size, 0.], [size, -size, 0.], [size, size, 0.], [-size, size, 0.]]
                .map(|p| project((offset + DVec3::from(g.cut_plane().transform_point(p))).to_array()));
            if matches!(g.joinery.mode, Joint::Connector(_)) {
                let [x, y] = g.joinery.xy;
                let circle = (0..48)
                    .map(|i| {
                        let angle = std::f64::consts::TAU * i as f64 / 48.;
                        let r = f64::from(g.joinery.radius);
                        project(
                            (offset
                                + DVec3::from(g.cut_plane().transform_point([
                                    x + r * angle.cos(),
                                    y + r * angle.sin(),
                                    0.,
                                ])))
                            .to_array(),
                        )
                    })
                    .collect();
                painter.add(Shape::closed_line(circle, Stroke::new(2., Color32::YELLOW)));
            }
            painter.add(Shape::convex_polygon(
                corners.to_vec(),
                Color32::from_white_alpha(48),
                Stroke::new(1.5, Color32::WHITE),
            ));
        }
        let positions: Vec<_> = g.picks.iter().map(|p| project(p.hit.world.transform_point(p.hit.local))).collect();
        for &p in &positions {
            painter.circle_filled(p, 4., Color32::YELLOW);
        }
        if let [a, b] = positions.as_slice() {
            painter.line_segment([*a, *b], Stroke::new(2., Color32::YELLOW));
        }
        let mut open = !ui.input(|i| i.key_pressed(Key::Escape));
        let title = TOOLS.iter().find(|t| t.0 == g.id).unwrap().1;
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
        if apply {
            ui.ctx().request_repaint();
            match self.editor.edit(|s| g.apply(s)) {
                Ok(()) => open = false,
                Err(e) => self.message = e,
            }
        }
        if open { self.gizmo = Some(g) } else { self.view = None }
    }
    pub(super) fn check_gizmo(&mut self) {
        if self.gizmo.as_ref().is_some_and(|g| {
            g.revision != self.editor.revision
                || !self.enabled(g.id)
                || !self.editor.scene.selected.contains(&g.selected)
        }) {
            self.view = None;
            self.gizmo = None;
        }
    }
}

#[cfg(test)]
mod tests;
