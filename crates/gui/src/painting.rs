//! Mesh hit testing and editing in the volume's coordinate system.
mod panel;
mod settings;
mod uv_editor;
use super::*;
use crate::section::Section;
use glam::{DVec3, Mat4};
use orca_edit::{PaintChannel, PaintStroke, PaintTool};
use orca_mesh::IndexedTriangleSet;
use orca_model::{FacetsAnnotation, ModelVolume};
use std::sync::{Mutex, Weak};

pub(super) struct Brush {
    pub channel: Option<PaintChannel>,
    pub slot: usize,
    pub kind: &'static str,
    radius: f32,
    height: f32,
    gap: f32,
    state: u8,
    /// The first digit of a filament above 9, and when it was typed.
    tens: Option<(u8, f64)>,
    pub vertical: bool,
    pub horizontal: bool,
    edge_detection: bool,
    overhang_only: bool,
    remap: Vec<u8>,
    pub previous: Option<Hit>,
    pub section: Option<Section>,
    last_section: Option<Section>,
    angle: f32,
    split: bool,
    pub overhang: Option<f32>,
    /// Where the button went down, for the vertical and horizontal brush.
    pub start: Option<Pos2>,
    /// While a button paints: whether it is the right one.
    pub stroke: Option<bool>,
    textures: Box<[Texture; 8]>,
    options: orca_edit::texture::Options,
    library: texture_library::Library,
    owner: Option<settings::Owner>,
}

pub(super) fn facets(v: &ModelVolume, channel: Option<PaintChannel>, slot: usize) -> &FacetsAnnotation {
    let Some(channel) = channel else {
        return &v.texture_displacement_facets[slot];
    };
    match channel {
        PaintChannel::Support => &v.supported_facets,
        PaintChannel::Seam => &v.seam_facets,
        PaintChannel::Colour => &v.mmu_segmentation_facets,
        PaintChannel::FuzzySkin => &v.fuzzy_skin_facets,
    }
}
#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub object: usize,
    pub volume: usize,
    pub instance: usize,
    pub facet: usize,
    pub world: Vec3,
    eye: Vec3,
}
pub(super) fn facets_mut(v: &mut ModelVolume, channel: PaintChannel) -> &mut FacetsAnnotation {
    match channel {
        PaintChannel::Support => &mut v.supported_facets,
        PaintChannel::Seam => &mut v.seam_facets,
        PaintChannel::Colour => &mut v.mmu_segmentation_facets,
        PaintChannel::FuzzySkin => &mut v.fuzzy_skin_facets,
    }
}
pub(super) fn hit(scene: &scene::Scene, m: Mat4, p: V2) -> Option<Hit> {
    section_hit(scene, m, p, None, None)
}
pub(super) fn section_hit(
    scene: &scene::Scene,
    m: Mat4,
    p: V2,
    section: Option<Section>,
    only: Option<(usize, usize)>,
) -> Option<Hit> {
    hit_volumes(scene, m, p, section, only, &|_, v| v.is_model_part())
}
/// As many triangles as one box holds
const CHUNK: usize = 64;
/// What was worked out for each mesh that is still there
pub(crate) struct PerMesh<T>(Mutex<Vec<(Weak<IndexedTriangleSet>, Arc<T>)>>);
impl<T> PerMesh<T> {
    pub const fn new() -> Self {
        Self(Mutex::new(vec![]))
    }
    pub fn get(&self, mesh: &Arc<IndexedTriangleSet>, make: impl FnOnce(&IndexedTriangleSet) -> T) -> Arc<T> {
        let Ok(mut known) = self.0.lock() else { return Arc::new(make(mesh)) };
        let key = Arc::downgrade(mesh);
        if let Some((_, value)) = known.iter().find(|k| k.0.ptr_eq(&key)) {
            return value.clone();
        }
        known.retain(|k| k.0.strong_count() > 0);
        let value = Arc::new(make(mesh));
        known.push((key, value.clone()));
        value
    }
}
/// The boxes around each so many triangles of a mesh, which are near each other in most files.
fn boxes(mesh: &Arc<IndexedTriangleSet>) -> Arc<Vec<[DVec3; 2]>> {
    static KNOWN: PerMesh<Vec<[DVec3; 2]>> = PerMesh::new();
    KNOWN.get(mesh, |mesh| {
        let around = |faces: &[[usize; 3]]| {
            let points = faces.iter().flatten().map(|&i| Vec3::from(mesh.vertices()[i]).as_dvec3());
            points.fold([DVec3::INFINITY, DVec3::NEG_INFINITY], |[lo, hi], p| [lo.min(p), hi.max(p)])
        };
        mesh.indices().chunks(CHUNK).map(around).collect()
    })
}
/// Whether a line from `a` along `d` may pass a box, with some room for rounding.
fn passes([lo, hi]: [DVec3; 2], a: DVec3, d: DVec3) -> bool {
    let room = DVec3::splat(1e-4 * (1. + (hi - lo).max_element() + a.abs().max_element()));
    let (s, t) = ((lo - room - a) / d, (hi + room - a) / d);
    s.min(t).max_element() <= s.max(t).min_element()
}
pub(super) fn hit_volumes(
    scene: &scene::Scene,
    m: Mat4,
    p: V2,
    section: Option<Section>,
    only: Option<(usize, usize)>,
    take: &dyn Fn(usize, &ModelVolume) -> bool,
) -> Option<Hit> {
    let mut nearest = 1.;
    let mut found = None;
    let inverse = m.inverse();
    for (object, o) in scene.model.objects.iter().enumerate() {
        for (instance, inst) in o.instances.iter().enumerate() {
            if only.is_some_and(|only| only != (object, instance)) {
                continue;
            }
            for (volume, v) in o.volumes.iter().enumerate().filter(|(j, v)| take(*j, v)) {
                let transform = inst.transform.compose(v.transform);
                let back = transform.inverse();
                // With perspective a depth of 1 is infinitely far away.
                let [from, to] = [0., 0.5].map(|z| {
                    DVec3::from(back.transform_point(inverse.project_point3(p.extend(z)).as_dvec3().to_array()))
                });
                let near: Vec<_> = boxes(&v.mesh).iter().map(|&b| passes(b, from, to - from)).collect();
                let faces = v.mesh.indices().iter().enumerate();
                for (facet, f) in faces.filter(|(i, _)| near[i / CHUNK]) {
                    let [a, b, c] = f
                        .map(|idx| m.project_point3(Vec3::from(transform.transform_point_f32(v.mesh.vertices()[idx]))));
                    let (u, v, w) = ((b - a).truncate(), (c - a).truncate(), p - a.truncate());
                    let d = u.perp_dot(v);
                    let (s, t) = (w.perp_dot(v) / d, u.perp_dot(w) / d);
                    let z = a.z + s * (b.z - a.z) + t * (c.z - a.z);
                    if s >= 0. && t >= 0. && s + t <= 1. && (0.0..nearest).contains(&z) {
                        let world = inverse.project_point3(p.extend(z));
                        if section.is_some_and(|s| world.dot(s.normal) > s.distance) {
                            continue;
                        }
                        nearest = z;
                        found = Some(Hit {
                            object,
                            volume,
                            instance,
                            facet,
                            world,
                            eye: inverse.project_point3(p.extend(0.)),
                        });
                    }
                }
            }
        }
    }
    found
}

impl Brush {
    pub fn new(id: &str) -> Self {
        let channel = match id {
            "gizmo_fdm_supports" => PaintChannel::Support,
            "gizmo_seam" => PaintChannel::Seam,
            "gizmo_mmu_segmentation" => PaintChannel::Colour,
            _ => PaintChannel::FuzzySkin,
        };
        Self {
            channel: (id != "gizmo_displacement").then_some(channel),
            slot: 0,
            kind: "paint_tool_circle",
            radius: 1.,
            height: 0.2,
            gap: 0.,
            state: 1,
            tens: None,
            vertical: false,
            horizontal: false,
            edge_detection: true,
            overhang_only: false,
            remap: vec![],
            previous: None,
            section: None,
            last_section: None,
            angle: 30.,
            split: true,
            overhang: None,
            start: None,
            stroke: None,
            textures: Box::default(),
            options: Default::default(),
            library: Default::default(),
            owner: None,
        }
    }
    /// The entry of the toolbar that opened the brush.
    pub fn tool(&self) -> &'static str {
        match self.channel {
            Some(PaintChannel::Support) => "gizmo_fdm_supports",
            Some(PaintChannel::Seam) => "gizmo_seam",
            Some(PaintChannel::Colour) => "gizmo_mmu_segmentation",
            Some(PaintChannel::FuzzySkin) => "gizmo_fuzzy_skin",
            None => "gizmo_displacement",
        }
    }
    pub fn apply(&self, s: &mut scene::Scene, h: Hit, erase: bool, secondary: bool) -> Result<(), String> {
        let o = &mut s.model.objects[h.object];
        let v = &mut o.volumes[h.volume];
        let transform = o.instances[h.instance].transform.compose(v.transform);
        let local = transform.inverse();
        let end = local.transform_point_f32(h.world.to_array());
        let prev = self.previous.filter(|p| {
            p.object == h.object
                && p.instance == h.instance
                && p.volume == h.volume
                && p.world != h.world
                && matches!(self.kind, "paint_tool_sphere" | "paint_tool_circle")
        });
        let radius = self.radius;
        let tool = match self.kind {
            "paint_tool_circle" if prev.is_some() => PaintTool::Capsule2D { radius, end },
            "paint_tool_sphere" if prev.is_some() => PaintTool::Capsule3D { radius, end },
            "smart_fill" => PaintTool::SmartFill(self.angle),
            "paint_tool_sphere" => PaintTool::Sphere(self.radius),
            "paint_tool_fill" => {
                PaintTool::Bucket { angle: if self.edge_detection { self.angle } else { -1. }, propagate: true }
            }
            "paint_tool_gap_fill" => PaintTool::GapFill(self.gap),
            "paint_tool_height_range" => PaintTool::HeightRange { z: h.world.z, height: self.height },
            "paint_tool_triangle" => PaintTool::Bucket { angle: 0., propagate: false },
            _ => PaintTool::Circle(self.radius),
        };
        let state = if erase {
            0
        } else if secondary {
            // `get_right_button_state_type`
            if matches!(self.channel, Some(PaintChannel::Support | PaintChannel::Seam)) { 2 } else { 0 }
        } else {
            self.state
        };
        let h = prev.unwrap_or(h);
        let stroke = PaintStroke {
            tool,
            facet: h.facet,
            hit: local.transform_point_f32(h.world.to_array()),
            eye: local.transform_point_f32(h.eye.to_array()),
            transform,
            clip: self.section.map(|s| s.local(transform)),
            state,
            split: self.split,
            partial: false,
            highlight_degrees: self.overhang.filter(|_| self.overhang_only).unwrap_or(0.),
            up: [0., 0., 1.],
        };
        if let Some(channel) = self.channel {
            orca_edit::paint(v, channel, stroke, |_, _| true).map_err(str::to_owned)
        } else {
            let mask = &mut v.texture_displacement_facets[self.slot];
            *mask = stroke.apply(&v.mesh, mask, |_, _| true)?;
            Ok(())
        }
    }
}

struct Texture {
    colors: bool,
    has_color: bool,
    uv: Option<uv_editor::Canvas>,
    unwrap: bool,
    seam: f32,
    refine: bool,
    edge: f64,
    projection: usize,
    tile: usize,
    scale: f32,
    angle: f32,
    offset: [f32; 2],
    invert: bool,
    midlevel: f32,
    smoothing: f32,
    adjustments: orca_edit::texture::Adjustments,
    png: Arc<[u8]>,
    blend: usize,
    depth: f32,
}
impl Default for Texture {
    fn default() -> Self {
        Self {
            colors: false,
            has_color: false,
            projection: 0,
            uv: None,
            unwrap: false,
            seam: 30.,
            refine: true,
            edge: 1.,
            tile: 1,
            scale: 12.5,
            angle: 0.,
            offset: [0.; 2],
            invert: false,
            midlevel: 0.,
            smoothing: 0.,
            adjustments: Default::default(),
            png: Arc::default(),
            blend: 0,
            depth: 0.4,
        }
    }
}
impl Texture {
    fn load(&mut self, png: Vec<u8>) {
        // The library encodes monochrome sources as Luma8 and colour as RGB8.
        self.has_color = image::ImageReader::with_format(std::io::Cursor::new(&png), image::ImageFormat::Png)
            .into_decoder()
            .is_ok_and(|d| image::ImageDecoder::color_type(&d).has_color());
        self.colors &= self.has_color;
        self.png = png.into();
    }

    fn controls(&mut self, ui: &mut Ui, options: &mut orca_edit::texture::Options) {
        for (label, index, choices) in [
            ("Projection", &mut self.projection, ["Triplanar", "Cylindrical", "Spherical"]),
            ("Tiling", &mut self.tile, ["Off", "Repeat", "Mirror"]),
        ] {
            let current = match *index {
                4 => "View projected",
                5 => "Model UV",
                _ => choices[*index],
            };
            ComboBox::from_label(label).selected_text(current).show_ui(ui, |ui| {
                for (i, name) in choices.into_iter().enumerate() {
                    crate::controls::row_value(ui, index, i, name);
                }
            });
        }
        ui.add(
            DragValue::new(&mut self.scale)
                .speed(0.1)
                .range(0.01..=10000.)
                .clamp_existing_to_range(false)
                .prefix("Size ")
                .suffix(" mm"),
        );
        ui.add(DragValue::new(&mut self.angle).prefix("Rotation ").suffix("°"));
        for (v, prefix) in self.offset.iter_mut().zip(["Offset X ", "Y "]) {
            ui.add(DragValue::new(v).speed(0.01).prefix(prefix));
        }
        ui.horizontal(|ui| {
            crate::controls::tick(ui, &mut self.invert, "Invert");
            ui.add_enabled(self.has_color, Checkbox::new(&mut self.colors, "Colors"));
        });
        let a = &mut self.adjustments;
        for (field, label, range) in [
            (&mut a.brightness, "Brightness", -1.0..=1.),
            (&mut a.contrast, "Contrast", -1.0..=1.),
            (&mut a.sharpness, "Sharpness", 0.0..=1.),
            (&mut a.blur, "Blur", 0.0..=1.),
            (&mut a.hue_deg, "Hue", -180.0..=180.),
        ] {
            ui.add(Slider::new(field, range).text(label));
        }
        ui.add(Slider::new(&mut self.midlevel, 0.0..=10.).clamping(SliderClamping::Edits).text("Midlevel"));
        if self.unwrap {
            ui.label("UV edits use the original mesh");
            return;
        }
        crate::controls::tick(ui, &mut self.refine, "Refine mesh");
        if self.refine {
            ui.add(
                DragValue::new(&mut self.edge)
                    .speed(0.05)
                    .range(0.01..=100.)
                    .clamp_existing_to_range(false)
                    .prefix("Edge length ")
                    .suffix(" mm"),
            );
            return;
        }
        ui.add(Slider::new(&mut self.smoothing, 0.0..=1.).clamping(SliderClamping::Edits).text("Edge smoothing"));
        crate::controls::tick(ui, &mut options.displace_border, "Displace border");
        ui.add(
            DragValue::new(&mut options.smooth_iterations)
                .range(0..=100)
                .clamp_existing_to_range(false)
                .prefix("Smoothing iterations "),
        );
        ui.add(Slider::new(&mut options.smooth_strength, 0.0..=1.).clamping(SliderClamping::Edits).text("Strength"));
    }
}
fn texture(s: &mut scene::Scene, settings: &[Texture], options: orca_edit::texture::Options) -> Result<(), String> {
    use orca_edit::texture::{self, Blend, Layer, Projection, Tile};
    let i = *s.selected.first().ok_or("Select an object")?;
    let o = &mut s.model.objects[i];
    let mut changed = false;
    if settings.iter().any(|t| !t.png.is_empty() && !t.unwrap && t.projection > 2) {
        return Err("Cannot apply view-projected or model UV textures".into());
    }
    let layers: Vec<_> = settings
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.png.is_empty())
        .map(|(slot, settings)| Layer {
            adjustments: settings.adjustments,
            color_enabled: settings.colors && settings.has_color,
            projection: [Projection::Triplanar, Projection::Cylindrical, Projection::Spherical]
                [if settings.unwrap { 0 } else { settings.projection }],
            edge_smoothing: settings.smoothing,
            slot,
            png: &settings.png,
            depth_mm: settings.depth,
            tile_mm: settings.scale,
            rotation_deg: settings.angle,
            offset: settings.offset,
            invert: settings.invert,
            midlevel: settings.midlevel,
            tile: [Tile::Off, Tile::Repeat, Tile::Mirror][settings.tile],
            blend: [Blend::Add, Blend::Subtract, Blend::Multiply, Blend::Divide, Blend::Override][settings.blend],
        })
        .collect();
    let mixed = s.config.bools("filament_is_mixed").unwrap_or_default();
    let palette: Vec<_> = s
        .config
        .strings("filament_colour")
        .unwrap_or_default()
        .iter()
        .take(32)
        .enumerate()
        .filter(|(index, _)| mixed.get(*index) != Some(&1))
        .map(|(i, text)| {
            let [r, g, b, _] = orca_config::flush::parse_color4(text);
            (i as u8, ([r, g, b], false))
        })
        .collect();
    if layers.iter().any(|l| l.color_enabled) && palette.is_empty() {
        return Err("No physical filament colors".into());
    }
    let mut lookup = texture::quantizer(&palette.iter().map(|p| p.1).collect::<Vec<_>>());
    for v in &mut o.volumes {
        if layers.iter().all(|l| v.texture_displacement_facets[l.slot].is_empty()) {
            continue;
        }
        let progress = |percent| crate::edit_worker::progress(percent, 100);
        let active = layers.iter().filter(|l| !v.texture_displacement_facets[l.slot].is_empty());
        let mut layouts = std::collections::HashMap::new();
        for l in active.clone().filter(|l| settings[l.slot].unwrap) {
            let canvas = settings[l.slot].uv.as_ref().ok_or("Open UV Editor to unwrap the painted patch")?;
            if !Arc::ptr_eq(&canvas.mesh, &v.mesh) || canvas.paint != v.texture_displacement_facets[l.slot] {
                return Err("Paint changed. Unwrap the patch again.".into());
            }
            layouts.insert(l.slot, canvas.edits.per_vertex(&canvas.layout, v.mesh.vertices().len()));
        }
        // Colors belong to the original faces, so painted colors keep the topology.
        let refine = active.clone().all(|l| settings[l.slot].refine && !l.color_enabled);
        let refined = if layouts.is_empty() && refine {
            let length = active.map(|l| settings[l.slot].edge).fold(f64::MAX, f64::min);
            texture::refined(v, &layers, length, progress)?
        } else {
            None
        };
        let texture::Bake { mesh, colors } = match refined {
            Some(mesh) => texture::Bake { mesh, colors: vec![] },
            None => texture::bake_slots(
                v,
                &layers,
                options,
                None,
                &layouts,
                |rgb| lookup(rgb).map(|index| palette[index as usize].0),
                progress,
            )?,
        };
        if colors.iter().any(|&c| c != 0) {
            v.mmu_segmentation_facets = orca_model::TriangleSelector::new(&mesh, &v.mmu_segmentation_facets)
                .overlay_filaments(&colors)
                .ok_or("Invalid texture colors")?;
        } else if mesh.vertices() == v.mesh.vertices() {
            continue;
        }
        v.mesh = Arc::new(mesh);
        for l in &layers {
            v.texture_displacement_facets[l.slot] = Default::default();
        }
        v.loaded_stats = None;
        changed = true;
    }
    if !changed {
        return Err("No displacement. The paint was kept.".into());
    }
    o.ensure_on_bed(false);
    Ok(())
}

impl App {
    pub(super) fn brush_bar(&mut self, ui: &mut Ui) {
        let Some(brush) = &mut self.prepare.brush else {
            return;
        };
        brush.load_settings(&self.editor.scene);
        let mut apply = false;
        let mut done = ui.input(|i| i.key_pressed(Key::Escape)) || self.editor.scene.selected.len() != 1;
        ui.horizontal_wrapped(|ui| {
            for (id, name, _) in shortcuts().filter(|r| r.0.starts_with("paint_tool_")) {
                ui.selectable_value(&mut brush.kind, id, self.cat.tr(name));
            }
            ui.selectable_value(&mut brush.kind, "smart_fill", self.cat.tr("Smart fill"));
            match brush.kind {
                "paint_tool_fill" | "smart_fill" => {
                    ui.add(Slider::new(&mut brush.angle, 0.0..=90.).suffix("°"));
                }
                "paint_tool_triangle" => {}
                "paint_tool_height_range" | "paint_tool_gap_fill" => {
                    ui.add(
                        DragValue::new(&mut brush.radius)
                            .range(0.1..=100.)
                            .speed(0.1)
                            .suffix(if brush.kind == "paint_tool_gap_fill" { " mm²" } else { " mm" }),
                    );
                }
                _ => {
                    ui.add(DragValue::new(&mut brush.radius).range(0.4..=8.).speed(0.1).suffix(" mm"));
                }
            }
            if matches!(brush.kind, "paint_tool_circle" | "paint_tool_sphere" | "paint_tool_height_range") {
                crate::controls::tick(ui, &mut brush.split, self.cat.tr("Split triangles"));
            }
            if let Some(&i) = self.editor.scene.selected.first() {
                let o = &self.editor.scene.model.objects[i];
                let mut ratio = brush.section.map_or(0., |s| s.ratio);
                let toggle = ui.selectable_label(brush.section.is_some(), self.cat.tr("Section view")).clicked();
                if toggle {
                    ratio = if brush.section.is_some() { 0. } else { brush.last_section.map_or(0.5, |s| s.ratio) };
                }
                let changed = ui.add(Slider::new(&mut ratio, 0.0..=1.)).changed();
                let reset =
                    ui.add_enabled(brush.section.is_some(), Button::new(self.cat.tr("Reset direction"))).clicked();
                if changed || reset || toggle {
                    let eye = self.camera.rotation().transpose().transform_vector3(Vec3::Z);
                    let normal = if reset { eye } else { brush.last_section.map_or(eye, |s| s.normal) };
                    brush.section = Section::new(o, normal, ratio);
                    brush.last_section = brush.section.or(brush.last_section);
                    self.view = None;
                }
            }
            if brush.channel.is_none() {
                for (index, t) in brush.textures.iter().enumerate() {
                    let label = format!("{}{}", index + 1, if t.png.is_empty() { "" } else { " •" });
                    if ui.selectable_value(&mut brush.slot, index, label).changed() {
                        self.view = None;
                        brush.previous = None;
                    }
                }
                let t = &mut brush.textures[brush.slot];
                crate::controls::tick(ui, &mut t.unwrap, "Unwrap");
                if t.unwrap {
                    if ui
                        .add(
                            DragValue::new(&mut t.seam)
                                .range(0.0..=180.)
                                .clamp_existing_to_range(false)
                                .prefix("Seam angle ")
                                .suffix("°"),
                        )
                        .changed()
                    {
                        t.uv = None;
                    }
                    if ui.button("UV Editor").clicked() {
                        let scene = &self.editor.scene;
                        let volumes: Vec<_> = scene
                            .selected
                            .iter()
                            .filter_map(|&i| scene.model.objects.get(i))
                            .flat_map(|o| &o.volumes)
                            .filter(|v| !v.texture_displacement_facets[brush.slot].is_empty())
                            .collect();
                        if let [v] = volumes.as_slice() {
                            if let Some(c) = &mut t.uv
                                && Arc::ptr_eq(&c.mesh, &v.mesh)
                                && c.paint == v.texture_displacement_facets[brush.slot]
                            {
                                c.open = true
                            } else {
                                match uv_editor::Canvas::new(v, brush.slot, t.seam) {
                                    Ok(c) => t.uv = Some(c),
                                    Err(e) => self.message = e,
                                }
                            }
                        } else {
                            self.message = "Paint one part to edit its UV islands".into()
                        }
                    }
                    if let Some(c) = &mut t.uv
                        && c.open
                    {
                        c.show(ui.ctx(), t.scale, t.angle, t.offset, t.tile != 0)
                    }
                }

                ui.menu_button("Texture", |ui| {
                    t.controls(ui, &mut brush.options);
                    let names = ["Add", "Subtract", "Multiply", "Divide", "Override"];
                    ComboBox::from_label("Blend").selected_text(names[t.blend]).show_ui(ui, |ui| {
                        for (i, name) in names.into_iter().enumerate() {
                            crate::controls::row_value(ui, &mut t.blend, i, name);
                        }
                    });
                });
                ui.add(
                    DragValue::new(&mut t.depth)
                        .range(0.01..=10.)
                        .clamp_existing_to_range(false)
                        .speed(0.01)
                        .prefix(self.cat.tr("Depth"))
                        .suffix(" mm"),
                );
                if let Err(e) = brush.library.picker(ui, &self.root, self.desktop.path.as_deref()) {
                    self.message = e;
                }
                if ui.button("Load texture").clicked() {
                    match brush.library.load() {
                        Ok(Some(bytes)) => t.load(bytes),
                        Ok(None) => (),
                        Err(e) => self.message = e,
                    }
                }
                if !t.png.is_empty() && ui.button("Remove texture from slot").clicked() {
                    t.load(vec![]);
                }
                // The project stores refinement on the volume, shared by all slots.
                let (refine, edge) = (t.refine, t.edge);
                for slot in brush.textures.iter_mut() {
                    (slot.refine, slot.edge) = (refine, edge);
                }
                if ui
                    .add_enabled(brush.textures.iter().any(|t| !t.png.is_empty()), Button::new(self.cat.tr("Apply")))
                    .clicked()
                {
                    apply = true;
                    done = true;
                }
            }
            done |= ui.button(self.cat.tr("Done")).clicked();
        });
        // Finish one undo step per interaction. An open panel must also reach Save and autosave.
        if !done
            && self.prepare.pending.is_none()
            && brush.channel.is_none()
            && ui.input(|i| !i.pointer.any_down() && !i.events.is_empty())
            && let Err(e) = brush.save_settings(&mut self.editor)
        {
            self.message = e;
        }
        if done {
            let Some(mut brush) = self.close_brush() else { return };
            if apply {
                let (layers, options) = (std::mem::take(&mut brush.textures), brush.options);
                self.run_edit(ui.ctx(), move |s| texture(s, layers.as_slice(), options));
            }
        }
    }

    /// Keeps the displacement settings, then closes the brush. While another edit runs,
    /// or if they cannot be kept, the brush stays open.
    pub(super) fn close_brush(&mut self) -> Option<Brush> {
        let brush = self.prepare.brush.as_mut()?;
        if brush.channel.is_none() {
            if self.prepare.pending.is_some() {
                self.message = "Another edit is still running".into();
                return None;
            }
            if let Err(e) = brush.save_settings(&mut self.editor) {
                self.message = e;
                return None;
            }
        }
        self.view = None;
        self.prepare.brush.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worker_texture_on_painted_cube() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let v = &mut e.scene.model.objects[0].volumes[0];
        for i in 0..v.mesh.indices().len() {
            assert!(v.texture_displacement_facets[0].set_triangle_from_string(i, "4"));
        }
        let original = v.mesh.clone();
        let mut image = resvg::tiny_skia::Pixmap::new(4, 4).unwrap();
        image.fill(resvg::tiny_skia::Color::WHITE);
        let png = image.encode_png().unwrap();
        let run = |editor: &mut Editor, stale: bool| -> Result<(), String> {
            let png = png.clone();
            let mut job = crate::edit_worker::Pending::start(editor, &Context::default(), move |s| {
                texture(s, &[Texture { png: png.into(), ..Default::default() }], Default::default())
            })?;
            if stale {
                editor.edit(|_| Ok(()))?;
            }
            let start = std::time::Instant::now();
            loop {
                if let Some(r) = job.poll(editor) {
                    return r;
                }
                assert!(start.elapsed().as_secs() < 20);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };
        assert_eq!(run(&mut e, true).unwrap_err(), "The project changed during the edit");
        assert_eq!(e.scene.model.objects[0].volumes[0].mesh.vertices(), original.vertices());
        run(&mut e, false)?;
        assert_ne!(e.scene.model.objects[0].volumes[0].mesh.vertices(), original.vertices());
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].volumes[0].mesh.vertices(), original.vertices());
        Ok(())
    }
    #[test]
    fn texture_on_painted_cube() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let v = &mut e.scene.model.objects[0].volumes[0];
        for i in 0..v.mesh.indices().len() {
            assert!(v.texture_displacement_facets[0].set_triangle_from_string(i, "4"));
        }
        let original = v.mesh.clone();
        let mut image = resvg::tiny_skia::Pixmap::new(4, 4).unwrap();
        image.fill(resvg::tiny_skia::Color::WHITE);
        let png = image.encode_png().unwrap();
        e.edit(|s| texture(s, &[Texture { png: png.into(), ..Default::default() }], Default::default()))?;
        assert_ne!(e.scene.model.objects[0].volumes[0].mesh.vertices(), original.vertices());
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].volumes[0].mesh.vertices(), original.vertices());
        Ok(())
    }
    #[test]
    fn color_bake_preserves_other_paint() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        e.scene.config.insert(
            "filament_colour",
            orca_config::Value::Strings(vec!["#FF0000".into(), "#0000FD".into(), "#0000FF".into()]),
        );
        e.scene.config.insert("filament_is_mixed", orca_config::Value::Bools(vec![0, 0, 1]));
        let v = &mut e.scene.model.objects[0].volumes[0];
        assert!(v.texture_displacement_facets[0].set_triangle_from_string(0, "4"));
        for face in [0, 1] {
            assert!(v.mmu_segmentation_facets.set_triangle_from_string(face, "841"));
        }
        let mut img = resvg::tiny_skia::Pixmap::new(2, 2).unwrap();
        img.fill(resvg::tiny_skia::Color::from_rgba8(0, 0, 255, 255));
        let mut t = Texture::default();
        t.load(img.encode_png().unwrap());
        assert!(t.has_color);
        t.colors = true;
        e.edit(|s| texture(s, &[t], Default::default()))?;
        let mask = &e.scene.model.objects[0].volumes[0].mmu_segmentation_facets;
        assert_eq!(mask.get_triangle_as_string(0), "8");
        assert_eq!(mask.get_triangle_as_string(1), "841");
        assert_eq!(mask.get_triangle_as_string(2), "");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("texture.3mf");
        job::save_new(&file, &e.scene.project()?)?;
        let mut copy = Editor::default();
        copy.load(&file)?;
        assert_eq!(mask, &copy.scene.model.objects[0].volumes[0].mmu_segmentation_facets);
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].volumes[0].mmu_segmentation_facets.get_triangle_as_string(0), "841");
        Ok(())
    }
    #[test]
    fn paint_project_and_undo() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let camera =
            camera::Camera { target: Vec3::from_array(e.scene.center().map(|x| x as f32)), ..Default::default() };
        let m = camera.matrix(V2::splat(500.));
        let center = Vec3::from_array(e.scene.model.bounding_box_exact().center().map(|x| x as f32));
        for tool in ["gizmo_fdm_supports", "gizmo_seam", "gizmo_fuzzy_skin", "gizmo_mmu_segmentation"] {
            let brush = Brush::new(tool);
            let p = hit(&e.scene, m, m.project_point3(center).truncate()).ok_or("no mesh hit")?;
            e.edit(|s| brush.apply(s, p, false, false))?;
            let painted = facets(&e.scene.model.objects[0].volumes[0], brush.channel, brush.slot);
            assert!(painted.uses_state(1), "{tool}");
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("paint.3mf");
            job::save_new(&file, &e.scene.project()?)?;
            let mut copy = Editor::default();
            copy.load(&file)?;
            assert_eq!(painted, facets(&copy.scene.model.objects[0].volumes[0], brush.channel, brush.slot), "{tool}");
            e.command("undo")?;
            assert!(facets(&e.scene.model.objects[0].volumes[0], brush.channel, brush.slot).is_empty());
        }
        Ok(())
    }

    #[test]
    fn section_and_drag() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let mut cam = camera::Camera::default();
        cam.view("view_top");
        cam.target = Vec3::from_array(e.scene.model.bounding_box_exact().center().map(|v| v as f32));
        cam.zoom = 10.;
        let matrix = cam.matrix(V2::splat(400.));
        let p = V2::new(-0.2, 0.07);
        let front = hit(&e.scene, matrix, p).unwrap();
        let back =
            section_hit(&e.scene, matrix, p, Section::new(&e.scene.model.objects[0], Vec3::Z, 0.5), None).unwrap();
        assert!((front.world.z - back.world.z - 20.).abs() < 0.001);
        let end = hit(&e.scene, matrix, V2::new(0.2, 0.07)).unwrap();
        for split in [true, false] {
            for kind in [
                "paint_tool_circle",
                "paint_tool_sphere",
                "paint_tool_fill",
                "smart_fill",
                "paint_tool_triangle",
                "paint_tool_height_range",
            ] {
                let mut brush = Brush::new("gizmo_seam");
                brush.kind = kind;
                brush.state = 2;
                brush.split = split;
                e.stroke(true, |s| brush.apply(s, front, false, false))?;
                brush.previous = Some(front);
                e.stroke(true, |s| brush.apply(s, end, false, false))?;
                e.end_drag();
                assert!(e.scene.model.objects[0].volumes[0].seam_facets.uses_state(2), "{kind}");
                e.command("undo")?;
                assert!(e.scene.model.objects[0].volumes[0].seam_facets.is_empty(), "{kind}");
            }
        }
        Ok(())
    }

    #[test]
    fn overlapping_texture_slots_undo_together() -> Result<(), String> {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
        let v = &mut e.scene.model.objects[0].volumes[0];
        let mut brush = Brush::new("gizmo_displacement");
        let mut img = resvg::tiny_skia::Pixmap::new(4, 4).unwrap();
        img.fill(resvg::tiny_skia::Color::WHITE);
        for slot in [0, 7] {
            for i in 0..v.mesh.indices().len() {
                assert!(v.texture_displacement_facets[slot].set_triangle_from_string(i, "4"));
            }
            brush.textures[slot].load(img.encode_png().unwrap());
        }
        brush.textures[7].blend = 1;
        brush.textures[7].depth = 0.2;
        let original = v.mesh.clone();
        let mut single = e.scene.clone();
        texture(&mut single, &brush.textures[..1], brush.options)?;
        e.edit(|s| texture(s, brush.textures.as_slice(), brush.options))?;
        let v = &e.scene.model.objects[0].volumes[0];
        assert_ne!(v.mesh.vertices(), original.vertices());
        assert_ne!(v.mesh.vertices(), single.model.objects[0].volumes[0].mesh.vertices());
        assert!(v.texture_displacement_facets.iter().all(|m| m.is_empty()));
        e.command("undo")?;
        let v = &e.scene.model.objects[0].volumes[0];
        assert_eq!(v.mesh.vertices(), original.vertices());
        assert!(!v.texture_displacement_facets[7].is_empty());
        Ok(())
    }
}
#[cfg(test)]
mod picking {
    use super::*;
    /// The boxes may only leave out triangles that the line misses.
    #[test]
    fn boxes_hide_no_triangle() {
        let mesh = Arc::new(orca_mesh::its_make_sphere(10., 0.05));
        let boxes = boxes(&mesh);
        let corner = |k: usize| Vec3::from(mesh.vertices()[k]).as_dvec3();
        let mut seed = 7u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / f64::from(1u32 << 31) * 2. - 1.
        };
        let mut hits = 0;
        for i in 0..300 {
            let a = DVec3::new(next(), next(), next()) * 30.;
            // Some lines run along an axis, where a slab has no width to divide by.
            let d = if i % 3 == 0 { DVec3::AXES[i / 3 % 3] } else { DVec3::new(next(), next(), next()) };
            let a = if i % 3 == 0 { a / 4. - d * 50. } else { a };
            for (k, f) in mesh.indices().iter().enumerate() {
                let [p, q, r] = f.map(corner);
                let (u, v) = (q - p, r - p);
                let n = d.cross(v);
                let (s, w) = (1. / u.dot(n), a - p);
                let (x, y) = (w.dot(n) * s, d.dot(w.cross(u)) * s);
                if x >= 0. && y >= 0. && x + y <= 1. {
                    hits += 1;
                    assert!(passes(boxes[k / CHUNK], a, d), "line {i}, triangle {k}");
                }
            }
        }
        assert!(hits > 100, "{hits}");
    }
}
