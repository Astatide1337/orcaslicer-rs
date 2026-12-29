//! GUI_Preview.cpp, Plater.cpp: one active plate and a read-only standalone viewer.
use super::*;
use glam::Mat4;
use orca_gcode_viewer::{Kind, Preview, View, render as gpu, widget::Controls};

#[derive(Default)]
pub(super) struct Tab {
    pub active: bool,
    preferred: Option<View>,
    data: Preview,
    controls: Controls,
    source: Option<PathBuf>,
    plates: Vec<usize>,
    plate: usize,
    revision: Option<u64>,
    shells: Vec<[[f32; 3]; 3]>,
    target: Option<Target>,
    camera: camera::Camera,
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
        Self { size, view, id, renderer: gpu::Renderer::new(&rs.device, format) }
    }
}

pub const VIEW_KEYS: &[&str] = &[
    "summary",
    "feature_type",
    "color_print",
    "speed",
    "actual_speed",
    "acceleration",
    "jerk",
    "height",
    "width",
    "volumetric_flow_rate",
    "actual_volumetric_flow_rate",
    "layer_time_linear",
    "layer_time_logarithmic",
    "fan_speed",
    "temperature",
    "pressure_advance",
];
impl Tab {
    pub fn apply_preferences(&mut self, d: &desktop::Desktop) {
        self.controls.settings.translucent = d.flag("preview_translucent_filaments");
        self.preferred = VIEW_KEYS
            .iter()
            .position(|k| *k == d.text("preview_default_view_type"))
            .map(|i| orca_gcode_viewer::widget::VIEWS_MENU[i].0);
        if let Some(view) = self.preferred {
            self.controls.settings.view = view;
        }
    }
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
            self.controls.settings.view =
                self.preferred.unwrap_or(if multi { View::ColorPrint } else { View::FeatureType });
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
    fn paint(&mut self, ui: &mut Ui, rs: &RenderState, frame: &orca_gcode_viewer::Frame) {
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let size = V2::new(rect.width(), rect.height()).max(V2::ONE);
        let camera = &mut self.camera;
        if self.fit || r.double_clicked() {
            let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            for v in self.data.vertices.iter().filter(|v| v.kind == Kind::Extrude) {
                let p = Vec3::from(v.position);
                min = min.min(p);
                max = max.max(p);
            }
            if min.is_finite() && max.is_finite() {
                camera.target = (min + max) * 0.5;
                camera.zoom = (size.min_element() * 0.86 / (max - min).length().max(1.)) as f64;
            }
            self.fit = false;
        }
        let d = r.drag_delta();
        if r.dragged_by(PointerButton::Primary) {
            camera.yaw += d.x * 0.5;
            camera.zenith = (camera.zenith + d.y * 0.5).clamp(0., 180.);
        } else if r.dragged() {
            camera.pan(d.x, d.y);
        }
        if r.hovered() {
            camera.wheel(ui.input(|i| i.smooth_scroll_delta.y as f64) / 50., 0.01);
        }
        let rotation =
            Mat4::from_rotation_x(-camera.zenith.to_radians()) * Mat4::from_rotation_z(camera.yaw.to_radians());
        let eye = camera.target + rotation.transpose().transform_vector3(Vec3::Z * 1000.);
        let view = rotation * Mat4::from_translation(-eye);
        let h = size * 0.5 / camera.zoom as f32;
        let projection = Mat4::orthographic_rh_gl(-h.x, h.x, -h.y, h.y, 0.01, 2000.);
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
                frame,
                camera: &cam,
                shells: if self.controls.show_shells { &self.shells } else { &[] },
                show_marker: self.controls.show_marker,
            },
        );
        rs.queue.submit([encoder.finish()]);
        ui.painter().image(target.id, rect, Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)), Color32::WHITE);
    }
}

impl App {
    pub fn show_preview(&mut self, ui: &mut Ui, rs: Option<&RenderState>) {
        let tab = &mut self.preview;
        if tab.source.is_none()
            && (tab.revision != Some(self.editor.revision) || tab.plate != self.editor.scene.current + 1)
        {
            if self.job.is_none()
                && ui
                    .add_enabled(!self.editor.scene.model.objects.is_empty(), Button::new(self.cat.tr("Slice plate")))
                    .clicked()
            {
                self.action("slice_plate", ui.ctx());
            }
            return;
        }
        let mut plate = tab.plate;
        let before = tab.data.ticks.clone();
        let frame = SidePanel::right("legend")
            .default_width(325.)
            .show_inside(ui, |ui| {
                ui.add_enabled_ui(self.job.is_none(), |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for &i in &tab.plates {
                            ui.selectable_value(&mut plate, i, format!("{} {i}", self.cat.tr("Plate")));
                        }
                    })
                });
                ScrollArea::vertical()
                    .show(ui, |ui| tab.controls.show_translated(ui, &mut tab.data, &|s| self.cat.tr(s).to_owned()))
                    .inner
            })
            .inner;
        if let Some(rs) = rs {
            tab.paint(ui, rs, &frame);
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
