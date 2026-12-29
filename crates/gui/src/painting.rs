//! Mesh hit testing and editing in the volume's coordinate system.
mod uv_editor;
use super::*;
use glam::Mat4;
use orca_edit::{PaintChannel, PaintStroke, PaintTool};
use orca_model::{FacetsAnnotation, ModelVolume};

pub(super) struct Brush {
    pub channel: Option<PaintChannel>,
    depth: f32,
    pub kind: &'static str,
    radius: f32,
    state: u8,
    pub previous: Option<Hit>,
    pub section: Option<f32>,
    angle: f32,
    split: bool,
    overhang: f32,
    texture: Texture,
}

pub(super) fn facets(v: &ModelVolume, channel: Option<PaintChannel>) -> &FacetsAnnotation {
    let Some(channel) = channel else {
        return &v.texture_displacement_facets[0];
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
pub(super) fn hit(scene: &scene::Scene, m: Mat4, p: V2) -> Option<Hit> {
    section_hit(scene, m, p, None)
}
pub(super) fn section_hit(scene: &scene::Scene, m: Mat4, p: V2, section: Option<f32>) -> Option<Hit> {
    let mut nearest = 1.;
    let mut found = None;
    let inverse = m.inverse();
    for (object, o) in scene.model.objects.iter().enumerate() {
        for (instance, inst) in o.instances.iter().enumerate() {
            for (volume, v) in o.volumes.iter().enumerate().filter(|(_, v)| v.is_model_part()) {
                let transform = inst.transform.compose(v.transform);
                for (facet, f) in v.mesh.indices().iter().enumerate() {
                    let [a, b, c] = f
                        .map(|idx| m.project_point3(Vec3::from(transform.transform_point_f32(v.mesh.vertices()[idx]))));
                    let (u, v, w) = ((b - a).truncate(), (c - a).truncate(), p - a.truncate());
                    let d = u.perp_dot(v);
                    let (s, t) = (w.perp_dot(v) / d, u.perp_dot(w) / d);
                    let z = a.z + s * (b.z - a.z) + t * (c.z - a.z);
                    if s >= 0. && t >= 0. && s + t <= 1. && (0.0..nearest).contains(&z) {
                        let world = inverse.project_point3(p.extend(z));
                        if section.is_some_and(|height| world.z > height) {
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
            depth: 0.4,
            kind: "paint_tool_circle",
            radius: 1.,
            state: 1,
            previous: None,
            section: None,
            angle: 30.,
            split: true,
            overhang: 0.,
            texture: Texture::default(),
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
            "paint_tool_fill" => PaintTool::Bucket { angle: self.angle, propagate: true },
            "paint_tool_gap_fill" => PaintTool::GapFill(self.radius),
            "paint_tool_height_range" => PaintTool::HeightRange { z: h.world.z, height: self.radius },
            "paint_tool_triangle" => PaintTool::Bucket { angle: 0., propagate: false },
            _ => PaintTool::Circle(self.radius),
        };
        let state = if erase {
            0
        } else if secondary && !matches!(self.channel, Some(PaintChannel::Colour)) {
            2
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
            clip: self.section.map(|z| {
                let [a, b, c] = transform.linear()[2].map(|x| x as f32);
                [a, b, c, z - transform.offset()[2] as f32]
            }),
            state,
            split: self.split,
            partial: false,
            highlight_degrees: self.overhang,
            up: [0., 0., 1.],
        };
        if let Some(channel) = self.channel {
            orca_edit::paint(v, channel, stroke, |_, _| true).map_err(str::to_owned)
        } else {
            let mask = &mut v.texture_displacement_facets[0];
            *mask = stroke.apply(&v.mesh, mask, |_, _| true)?;
            Ok(())
        }
    }
}

struct Texture {
    uv: Option<uv_editor::Canvas>,
    unwrap: bool,
    seam: f32,
    projection: usize,
    tile: usize,
    scale: f32,
    angle: f32,
    offset: [f32; 2],
    invert: bool,
    midlevel: f32,
    smoothing: f32,
    options: orca_edit::texture::Options,
}
impl Default for Texture {
    fn default() -> Self {
        Self {
            projection: 0,
            uv: None,
            unwrap: false,
            seam: 30.,
            tile: 1,
            scale: 12.5,
            angle: 0.,
            offset: [0.; 2],
            invert: false,
            midlevel: 0.,
            smoothing: 0.,
            options: Default::default(),
        }
    }
}
impl Texture {
    fn controls(&mut self, ui: &mut Ui) {
        for (label, index, choices) in [
            ("Projection", &mut self.projection, ["Triplanar", "Cylindrical", "Spherical"]),
            ("Tiling", &mut self.tile, ["Off", "Repeat", "Mirror"]),
        ] {
            ComboBox::from_label(label).selected_text(choices[*index]).show_ui(ui, |ui| {
                for (i, name) in choices.into_iter().enumerate() {
                    ui.selectable_value(index, i, name);
                }
            });
        }
        ui.add(DragValue::new(&mut self.scale).speed(0.1).range(0.01..=10000.).prefix("Size ").suffix(" mm"));
        ui.add(DragValue::new(&mut self.angle).prefix("Rotation ").suffix("°"));
        for (v, prefix) in self.offset.iter_mut().zip(["Offset X ", "Y "]) {
            ui.add(DragValue::new(v).speed(0.01).prefix(prefix));
        }
        ui.checkbox(&mut self.invert, "Invert");
        ui.add(Slider::new(&mut self.midlevel, 0.0..=1.).text("Midlevel"));
        ui.add(Slider::new(&mut self.smoothing, 0.0..=1.).text("Edge smoothing"));
        ui.checkbox(&mut self.options.displace_border, "Displace border");
        ui.add(DragValue::new(&mut self.options.smooth_iterations).range(0..=100).prefix("Smoothing iterations "));
        ui.add(Slider::new(&mut self.options.smooth_strength, 0.0..=1.).text("Strength"));
    }
}
fn texture(s: &mut scene::Scene, png: &[u8], depth: f32, settings: &Texture) -> Result<(), String> {
    use orca_edit::texture::{self, Blend, Layer, Projection, Tile};
    let i = *s.selected.first().ok_or("Select an object")?;
    let o = &mut s.model.objects[i];
    let mut changed = false;
    for v in &mut o.volumes {
        if v.texture_displacement_facets[0].is_empty() {
            continue;
        }
        let layer = Layer {
            projection: [Projection::Triplanar, Projection::Cylindrical, Projection::Spherical][settings.projection],
            edge_smoothing: settings.smoothing,
            slot: 0,
            png,
            depth_mm: depth,
            tile_mm: settings.scale,
            rotation_deg: settings.angle,
            offset: settings.offset,
            invert: settings.invert,
            midlevel: settings.midlevel,
            tile: [Tile::Off, Tile::Repeat, Tile::Mirror][settings.tile],
            blend: Blend::Add,
        };
        let uv = if settings.unwrap {
            let canvas = settings.uv.as_ref().ok_or("Open UV Editor to unwrap the painted patch")?;
            if !Arc::ptr_eq(&canvas.mesh, &v.mesh) || canvas.paint != v.texture_displacement_facets[0] {
                return Err("Paint changed. Unwrap the patch again.".into());
            }
            Some(canvas.edits.per_vertex(&canvas.layout, v.mesh.vertices().len()))
        } else {
            None
        };
        let mesh = texture::displace_uv(v, &[layer], settings.options, uv.as_deref(), |_| true)?;
        if mesh.vertices() == v.mesh.vertices() {
            return Err("No vertices displaced".into());
        }
        v.mesh = Arc::new(mesh);
        v.texture_displacement_facets[0] = Default::default();
        v.loaded_stats = None;
        changed = true;
    }
    if !changed {
        return Err("No painted areas".into());
    }
    o.ensure_on_bed(false);
    Ok(())
}

impl App {
    pub(super) fn brush_bar(&mut self, ui: &mut Ui) {
        let Some(brush) = &mut self.prepare.brush else {
            return;
        };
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
                ui.checkbox(&mut brush.split, self.cat.tr("Split triangles"));
            }
            if matches!(brush.channel, Some(PaintChannel::Support | PaintChannel::Seam)) {
                ui.radio_value(&mut brush.state, 1, self.cat.tr("Enforce"));
                ui.radio_value(&mut brush.state, 2, self.cat.tr("Block"));
            }
            if matches!(brush.channel, Some(PaintChannel::Support)) {
                ui.add(
                    DragValue::new(&mut brush.overhang)
                        .range(0.0..=90.)
                        .prefix(self.cat.tr("Overhang angle"))
                        .suffix("°"),
                );
            }
            if let Some(&i) = self.editor.scene.selected.first() {
                let bounds = self.editor.scene.model.objects[i].bounding_box_exact();
                let mut section = brush.section.is_some();
                if ui.checkbox(&mut section, self.cat.tr("Section view")).changed() {
                    brush.section = section.then_some(bounds.center()[2] as f32);
                }
                if let Some(height) = &mut brush.section {
                    ui.add(Slider::new(height, bounds.min[2] as f32..=bounds.max[2] as f32).suffix(" mm"));
                }
            }
            if matches!(brush.channel, Some(PaintChannel::Colour)) {
                let n = self.settings.bundle.as_ref().map_or(1, |b| b.filament_names.len()).clamp(1, 32) as u8;
                ui.add(DragValue::new(&mut brush.state).range(1..=n).prefix(self.cat.tr("Filament")));
            }
            if brush.channel.is_none() {
                ui.menu_button("Texture", |ui| brush.texture.controls(ui));
                let tex = &mut brush.texture;
                ui.checkbox(&mut tex.unwrap, "Unwrap");
                if tex.unwrap {
                    if ui
                        .add(DragValue::new(&mut tex.seam).range(0.0..=180.).prefix("Seam angle ").suffix("°"))
                        .changed()
                    {
                        tex.uv = None;
                    }
                    if ui.button("UV Editor").clicked() {
                        let scene = &self.editor.scene;
                        let volumes: Vec<_> = scene
                            .selected
                            .iter()
                            .filter_map(|&i| scene.model.objects.get(i))
                            .flat_map(|o| &o.volumes)
                            .filter(|v| !v.texture_displacement_facets[0].is_empty())
                            .collect();
                        if let [v] = volumes.as_slice() {
                            if let Some(c) = &mut tex.uv
                                && Arc::ptr_eq(&c.mesh, &v.mesh)
                                && c.paint == v.texture_displacement_facets[0]
                            {
                                c.open = true
                            } else {
                                match uv_editor::Canvas::new(v, tex.seam) {
                                    Ok(c) => tex.uv = Some(c),
                                    Err(e) => self.message = e,
                                }
                            }
                        } else {
                            self.message = "Paint one part to edit its UV islands".into()
                        }
                    }
                    if let Some(c) = &mut tex.uv
                        && c.open
                    {
                        c.show(ui.ctx(), tex.scale, tex.angle, tex.offset, tex.tile != 0)
                    }
                }
                ui.add(
                    DragValue::new(&mut brush.depth)
                        .range(0.01..=10.)
                        .speed(0.01)
                        .prefix(self.cat.tr("Depth"))
                        .suffix(" mm"),
                );
                if ui.button(self.cat.tr("Apply")).clicked() {
                    match dialog::pick("*.png *.PNG")
                        .and_then(|p| p.map(|p| std::fs::read(p).map_err(|e| e.to_string())).transpose())
                    {
                        Ok(Some(bytes)) => {
                            match self.editor.edit(|s| texture(s, &bytes, brush.depth, &brush.texture)) {
                                Ok(()) => done = true,
                                Err(e) => self.message = e,
                            }
                        }
                        Ok(None) => {}
                        Err(e) => self.message = e,
                    }
                }
            }
            done |= ui.button(self.cat.tr("Done")).clicked();
        });
        if done {
            self.prepare.brush = None;
            self.view = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        e.edit(|s| texture(s, &png, 0.4, &Texture::default()))?;
        assert_ne!(e.scene.model.objects[0].volumes[0].mesh.vertices(), original.vertices());
        e.command("undo")?;
        assert_eq!(e.scene.model.objects[0].volumes[0].mesh.vertices(), original.vertices());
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
            let painted = facets(&e.scene.model.objects[0].volumes[0], brush.channel);
            assert!(painted.uses_state(1), "{tool}");
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("paint.3mf");
            job::save_new(&file, &e.scene.project()?)?;
            let mut copy = Editor::default();
            copy.load(&file)?;
            assert_eq!(painted, facets(&copy.scene.model.objects[0].volumes[0], brush.channel), "{tool}");
            e.command("undo")?;
            assert!(facets(&e.scene.model.objects[0].volumes[0], brush.channel).is_empty());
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
        let back = section_hit(&e.scene, matrix, p, Some(cam.target.z)).unwrap();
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
}
