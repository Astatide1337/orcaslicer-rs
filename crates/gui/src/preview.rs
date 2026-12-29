//! GUI_Preview.cpp, Plater.cpp: one active plate and a read-only standalone viewer.
use super::*;
use glam::Mat4;
use orca_gcode_viewer::{Kind, Preview, View, render as gpu, widget::Controls};

#[derive(Default)]
pub(super) struct Tab {
    pub active: bool,
    data: Preview,
    controls: Controls,
    source: Option<PathBuf>,
    plates: Vec<usize>,
    plate: usize,
    revision: Option<u64>,
    shells: Vec<[[f32; 3]; 3]>,
    target: Option<Target>,
    bed: Option<Arc<render::View>>,
    fit: bool,
}
struct Target {
    size: [u32; 2],
    view: wgpu::TextureView,
    id: TextureId,
    renderer: gpu::Renderer,
}
impl Target {
    fn new(rs: &RenderState, size: [u32; 2]) -> Self {
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let view = rs
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Preview"),
                size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let id = rs.renderer.write().register_native_texture(&rs.device, &view, wgpu::FilterMode::Linear);
        Self { size, view, id, renderer: gpu::Renderer::overlay(&rs.device, format) }
    }
}

impl Tab {
    pub fn leave_file(&mut self) {
        self.active = false;
        self.source = None;
    }
    pub fn external(&self) -> bool {
        self.active && self.source.is_some()
    }
    fn load(&mut self, path: &Path, plate: usize, editor: Option<&Editor>) -> Result<(), String> {
        let mut data = Preview::open(path, plate).map_err(|e| e.to_string())?;
        if data.layers.is_empty() {
            return Err("No moves".into());
        }
        self.bed = None;
        self.shells.clear();
        self.controls.read_only = editor.is_none();
        self.revision = editor.map(|e| e.revision);
        if let Some(e) = editor {
            let scene = &e.scene;
            self.controls.has_template = scene.config.string("template_custom_gcode").is_some_and(|s| !s.is_empty());
            self.controls.read_only =
                scene.config.get("print_sequence").and_then(|v| v.serialize().ok()).as_deref() == Some("by object");
            data.set_commands(&scene.model.plates_custom_gcodes.get(&(plate - 1)).cloned().unwrap_or_default());
            let bed = &scene.plates.plates[plate - 1];
            let origin = Vec3::from_array(bed.origin.map(|x| x as f32));
            for (o, i) in bed.instances() {
                let obj = &scene.model.objects[o];
                let mut mesh = obj.raw_mesh();
                obj.instances[i].transform_mesh(&mut mesh, false);
                self.shells.extend(
                    mesh.indices().iter().map(|f| f.map(|j| (Vec3::from(mesh.vertices()[j]) - origin).to_array())),
                );
            }
        }
        let mut tools = data.vertices.iter().filter(|v| v.kind == Kind::Extrude).map(|v| v.tool);
        let first = tools.next();
        let multi = tools.any(|t| Some(t) != first);
        if self.plate != plate || !self.active || self.source.is_some() || editor.is_none() {
            self.controls.settings.view = if multi { View::ColorPrint } else { View::FeatureType };
            self.controls.settings.layers = [0, usize::MAX];
            self.fit = true;
        }
        self.controls.settings.moves = [0, usize::MAX];
        self.controls.settings.top_layer_only = true;
        self.data = data;
        self.plate = plate;
        self.active = true;
        Ok(())
    }
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        let plates = orca_gcode_viewer::plate_numbers(path).map_err(|e| e.to_string())?;
        self.load(path, *plates.first().ok_or("No G-code found")?, None)?;
        self.plates = plates;
        self.source = Some(path.to_owned());
        Ok(())
    }
    pub fn sliced(&mut self, out: &job::Output, editor: &Editor) -> Result<(), String> {
        self.load(&out.path(), editor.scene.current + 1, Some(editor))?;
        self.source = None;
        self.plates = (1..=editor.scene.plates.plates.len()).collect();
        Ok(())
    }
    fn paint(&mut self, ui: &mut Ui, rs: &RenderState, scene: &scene::Scene, camera: &camera::Camera, rect: Rect) {
        let size = V2::new(rect.width(), rect.height()).max(V2::ONE);
        let m = camera.matrix(size);
        // GLCanvas3D::_render_background sends bottom_color to both gradient stops.
        let background = if ui.visuals().dark_mode { Color32::from_rgb(84, 84, 90) } else { Color32::from_gray(231) };
        ui.painter().rect_filled(rect, 0., background);
        let bed = self
            .bed
            .get_or_insert_with(|| Arc::new(render::View::build(rs, scene, self.revision.unwrap_or_default(), true)));
        bed.paint(rs, ui.painter(), rect, m);
        let origin = Vec3::from_array(scene.plates.plates[scene.current].origin.map(|x| x as f32));
        let project = |p| {
            let q = m.project_point3(p);
            rect.center() + vec2(q.x, -q.y) * rect.size() * 0.5
        };
        let start = project(origin);
        for (axis, color) in
            [(Vec3::X, Color32::RED), (Vec3::Y, Color32::from_rgb(29, 165, 65)), (Vec3::Z, Color32::BLUE)]
        {
            let d = project(origin + axis * 25.) - start;
            if d.length_sq() > 1. {
                ui.painter().arrow(start, d, Stroke::new(2., color));
            }
        }
        let slot = ui.painter().add(Shape::Noop);
        let frame = self.controls.show(ui, &mut self.data);
        let eye = camera.target + camera.rotation().transpose().transform_vector3(Vec3::Z * 1000.) - origin;
        let view = camera.rotation() * Mat4::from_translation(-eye);
        // The viewer's shader expects OpenGL depth, Prepare uses WebGPU depth.
        let gl = Mat4::from_translation(-Vec3::Z) * Mat4::from_scale(Vec3::new(1., 1., 2.));
        let projection = gl * m * Mat4::from_translation(origin) * view.inverse();
        let cam =
            gpu::Camera { eye: eye.to_array(), view: view.to_cols_array(), projection: projection.to_cols_array() };
        let size = (size * ui.pixels_per_point()).as_uvec2().to_array();
        if self.target.as_ref().is_some_and(|t| t.size != size) {
            rs.renderer.write().free_texture(&self.target.take().unwrap().id);
        }
        let target = self.target.get_or_insert_with(|| Target::new(rs, size));
        let mut encoder = rs.device.create_command_encoder(&Default::default());
        target.renderer.draw(
            &rs.device,
            &mut encoder,
            &target.view,
            size,
            &gpu::Scene {
                preview: &self.data,
                frame: &frame,
                camera: &cam,
                shells: if self.controls.show_shells { &self.shells } else { &[] },
                show_marker: self.controls.show_marker,
            },
        );
        rs.queue.submit([encoder.finish()]);
        ui.painter()
            .set(slot, Shape::image(target.id, rect, Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)), Color32::WHITE));
    }
}

impl App {
    pub fn show_preview(&mut self, ui: &mut Ui, rs: Option<&RenderState>) {
        let tab = &mut self.preview;
        if tab.source.is_none()
            && (tab.revision != Some(self.editor.revision) || tab.plate != self.editor.scene.current + 1)
        {
            if self.job.is_none()
                && ui.add_enabled(!self.editor.scene.model.objects.is_empty(), Button::new("Slice plate")).clicked()
            {
                self.action("slice_plate", ui.ctx());
            }
            return;
        }
        let mut plate = tab.plate;
        let before = tab.data.ticks.clone();
        let rect = ui.available_rect_before_wrap();
        let r = ui.interact(rect, ui.id().with("preview canvas"), Sense::click_and_drag());
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            if let Some(rs) = rs {
                tab.paint(ui, rs, &self.editor.scene, &self.camera, rect);
            } else {
                tab.controls.show(ui, &mut tab.data);
            }
        });
        self.camera.navigate(ui, &r, &self.editor.scene, &mut tab.fit, &mut self.previous_fit);
        if tab.plates.len() > 1 {
            Area::new("Plate list".into()).fixed_pos(rect.left_top()).movable(false).show(ui.ctx(), |ui| {
                ui.add_enabled_ui(self.job.is_none(), |ui| {
                    for &i in &tab.plates {
                        ui.selectable_value(&mut plate, i, format!("Plate {i}"));
                    }
                });
            });
        }
        if tab.data.ticks != before {
            let result = self.editor.edit(|s| {
                let info = s.model.plates_custom_gcodes.entry(s.current).or_default();
                // Keep commands outside the displayed layer range and original Z precision.
                for (layer, tick) in &before {
                    if !tab.data.ticks.contains_key(layer)
                        && let Some(i) = info
                            .gcodes
                            .iter()
                            .position(|t| (t.print_z - tick.print_z).abs() < 0.0011 && t.kind == tick.kind)
                    {
                        info.gcodes.remove(i);
                    }
                }
                for (layer, tick) in &tab.data.ticks {
                    if !before.contains_key(layer) {
                        info.gcodes.push(tick.clone());
                    }
                }
                info.gcodes.sort_by(|a, b| a.print_z.total_cmp(&b.print_z));
                info.check_mode();
                Ok(())
            });
            match result {
                Ok(()) => self.action("slice_plate", ui.ctx()),
                Err(e) => {
                    tab.data.ticks = before;
                    self.message = e;
                }
            }
        } else if plate != tab.plate {
            if let Some(path) = tab.source.clone() {
                if let Err(e) = tab.load(&path, plate, None) {
                    self.message = e;
                }
            } else {
                self.editor.scene.current = plate - 1;
                self.action("slice_plate", ui.ctx());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn standalone_scrub() {
        let mut app = App::new(Path::new("."));
        app.load(Path::new("../gcode-viewer/tests/small.gcode"));
        assert!(app.preview.external() && app.preview.controls.read_only, "{}", app.message);
        let ctx = Context::default();
        let mut key = |key| {
            let events = [true, false]
                .map(|pressed| Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .to_vec();
            let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| app.draw(ctx, None));
        };
        key(Key::C);
        key(Key::Home);
        assert!(app.preview.controls.show_text);
        let frame = app.preview.data.frame(&app.preview.controls.settings);
        assert_eq!(frame.visible[1], frame.enabled[0]);
        assert!(!app.enabled("export_sliced_file"));
    }
}
