//! TextureImportDialog.cpp, TexturePreviewCanvas.
use super::Paint;
use eframe::{
    egui::*,
    egui_wgpu::{self, CallbackResources, CallbackTrait, RenderState},
};
use glam::{Mat4, Vec3};
use std::sync::Arc;
use wgpu::{self as gpu, util::DeviceExt};

fn centered(position: Vec3, center: Vec3) -> Vec3 {
    position - center
}

struct Camera {
    pitch: f32,
    yaw: f32,
    pan: Vec2,
    zoom: f32,
}
impl Default for Camera {
    fn default() -> Self {
        Self { pitch: -30., yaw: 30., pan: Vec2::ZERO, zoom: 1. }
    }
}
impl Camera {
    fn drag(&mut self, rotate: bool, delta: Vec2, size: Vec2) {
        if rotate {
            self.yaw += delta.x * 0.5;
            self.pitch = (self.pitch + delta.y * 0.5).clamp(-89., 89.);
        } else {
            self.pan += delta / size * vec2(2., -2.) / self.zoom;
        }
    }
    fn view(&self, radius: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(self.pan.x, self.pan.y, -3. / self.zoom) * radius)
            * Mat4::from_rotation_x(self.pitch.to_radians())
            * Mat4::from_rotation_y(self.yaw.to_radians())
    }
}

#[derive(Default)]
pub(super) struct Preview {
    camera: Camera,
    scene: Option<Arc<Scene>>,
}
impl Preview {
    pub(super) fn invalidate(&mut self) {
        self.scene = None;
    }
}
#[derive(PartialEq)]
enum Mode {
    Original,
    Converted,
    Filaments,
}
struct Scene {
    mode: Mode,
    palette: Vec<[u8; 3]>,
    radius: f32,
    vertices: Vec<(gpu::Buffer, u32)>,
    uniform: gpu::Buffer,
    group: gpu::BindGroup,
    clear: gpu::RenderPipeline,
    draw: gpu::RenderPipeline,
}

impl Scene {
    fn build(rs: &RenderState, paint: &Paint, mode: Mode, palette: Vec<[u8; 3]>) -> Self {
        let device = &rs.device;
        let shader = device.create_shader_module(wgpu::include_wgsl!("preview.wgsl"));
        let uniform = device.create_buffer(&gpu::BufferDescriptor {
            label: Some("Import camera"),
            size: 144,
            usage: gpu::BufferUsages::UNIFORM | gpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&gpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[gpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: gpu::ShaderStages::VERTEX_FRAGMENT,
                ty: gpu::BindingType::Buffer {
                    ty: gpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let group = device.create_bind_group(&gpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[gpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        let pipeline = device.create_pipeline_layout(&gpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let make = |vertex, fragment, buffers: &[gpu::VertexBufferLayout<'_>], depth_compare| {
            device.create_render_pipeline(&gpu::RenderPipelineDescriptor {
                label: Some("Import Model"),
                layout: Some(&pipeline),
                vertex: gpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers,
                },
                fragment: Some(gpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(rs.target_format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: Some(gpu::DepthStencilState {
                    format: gpu::TextureFormat::Depth24Plus,
                    depth_write_enabled: true,
                    depth_compare,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        let clear = make("background", "clear", &[], gpu::CompareFunction::Always);
        let draw = make(
            "model",
            "shade",
            &[gpu::VertexBufferLayout {
                array_stride: 16,
                step_mode: gpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0=>Float32x3,1=>Unorm8x4],
            }],
            gpu::CompareFunction::Less,
        );
        let mut vertices = vec![];
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = -lo;
        // Subtract the source center before applying the camera rotation.
        // Folding it into the matrix loses precision on offset geometry.
        for source in &paint.sources {
            for &v in paint.model.objects[source.object].volumes[0].mesh.vertices() {
                let p = Vec3::from(v);
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        let center = (hi + lo) * 0.5;
        let mut data = Vec::<[f32; 4]>::new();
        for (source, assigned) in paint.sources.iter().zip(&paint.assignments) {
            let volume = &paint.model.objects[source.object].volumes[0];
            let original = mode == Mode::Original;
            let mesh = if original { &*volume.mesh } else { assigned.mesh.as_ref().unwrap_or(&volume.mesh) };
            for (i, tri) in mesh.indices().iter().enumerate() {
                for &index in tri {
                    let p = centered(Vec3::from(mesh.vertices()[index]), center);
                    let [r, g, b] = if original {
                        source.samples.get(if source.vertex { index } else { i })
                    } else {
                        assigned.labels.get(i).and_then(|&slot| palette.get(slot))
                    }
                    .copied()
                    .unwrap_or([178; 3]);
                    data.push([p.x, p.y, p.z, f32::from_ne_bytes([r, g, b, 0])]);
                }
                if data.len() >= 3_000_000 || i + 1 == mesh.indices().len() {
                    vertices.push((
                        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("Import faces"),
                            contents: bytemuck::cast_slice(&data),
                            usage: gpu::BufferUsages::VERTEX,
                        }),
                        data.len() as u32,
                    ));
                    data.clear();
                }
            }
        }
        let radius = (hi - lo).length() * 0.5;
        let radius = if radius < 1e-6 { 1. } else { radius };
        Self { mode, palette, radius, vertices, uniform, group, clear, draw }
    }
}

struct Draw(Arc<Scene>);
impl CallbackTrait for Draw {
    fn paint(&self, _: PaintCallbackInfo, pass: &mut gpu::RenderPass<'static>, _: &CallbackResources) {
        let scene = &self.0;
        pass.set_bind_group(0, &scene.group, &[]);
        pass.set_pipeline(&scene.clear);
        pass.draw(0..3, 0..1);
        pass.set_pipeline(&scene.draw);
        for (buffer, n) in &scene.vertices {
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*n, 0..1);
        }
    }
}

impl Paint {
    pub(super) fn canvas(&mut self, app: &crate::App, ui: &mut Ui, rs: &RenderState, existing: &[String], size: Vec2) {
        let mut mode = Mode::Filaments;
        ui.horizontal(|ui| {
            if ui.button(app.tr("Original")).on_hover_text(app.tr("Your input texture model")).hovered() {
                mode = Mode::Original;
            }
            if ui.button(app.tr("Multi-Color")).on_hover_text(app.tr("Processed multi-color model")).hovered() {
                mode = Mode::Converted;
            }
        });
        let palette = match mode {
            Mode::Original => vec![],
            Mode::Converted => self.colors.clone(),
            Mode::Filaments => {
                let (indices, added, _) =
                    crate::texture_import::resolve(&self.colors, &self.slots, existing, &self.retained);
                let all = existing.iter().chain(&added).collect::<Vec<_>>();
                indices
                    .into_iter()
                    .zip(&self.colors)
                    .map(|(slot, &fallback)| {
                        let Some(hex) = slot.checked_sub(1).and_then(|i| all.get(i)) else { return fallback };
                        let [r, g, b, _] = orca_config::flush::parse_color4(hex);
                        [r, g, b]
                    })
                    .collect()
            }
        };
        if self.preview.scene.as_ref().is_none_or(|s| s.mode != mode || s.palette != palette) {
            self.preview.invalidate();
            self.preview.scene = Some(Arc::new(Scene::build(rs, self, mode, palette)));
        }
        let scene = self.preview.scene.as_ref().unwrap();
        let cam = &mut self.preview.camera;
        let (rect, response) = ui.allocate_exact_size(size, Sense::drag());
        if response.dragged() {
            cam.drag(response.dragged_by(PointerButton::Primary), response.drag_delta(), size);
        }
        if response.hovered() {
            let dy = ui.input(|i| i.raw_scroll_delta.y);
            if dy != 0. {
                cam.zoom = (cam.zoom * if dy > 0. { 1.1 } else { 0.9 }).clamp(0.1, 20.);
            }
        }
        let distance = scene.radius * 3. / cam.zoom;
        let projection = Mat4::perspective_rh(45f32.to_radians(), size.x / size.y, distance * 0.01, distance * 10.);
        let view = cam.view(scene.radius);
        let bg = if ui.visuals().dark_mode { 0.18 } else { 238. / 255. };
        rs.queue.write_buffer(&scene.uniform, 0, bytemuck::cast_slice(&[projection, view].map(|m| m.to_cols_array())));
        rs.queue.write_buffer(&scene.uniform, 128, bytemuck::cast_slice(&[bg, bg, bg, 1f32]));
        ui.painter().add(egui_wgpu::Callback::new_paint_callback(rect, Draw(scene.clone())));
        let button = Rect::from_min_size(rect.right_bottom() - vec2(60., 60.), Vec2::splat(40.));
        if ui.put(button, Button::new(app.tr("Reset"))).clicked() {
            *cam = Camera::default();
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_and_pan_follow_texture_preview_canvas() {
        let mut camera = Camera::default();
        let size = vec2(600., 400.);
        let center = Vec3::new(15., -30., 9.);
        let position = |cam: &Camera| cam.view(4.).transform_point3(centered(center, center));
        assert_eq!(position(&camera), Vec3::new(0., 0., -12.));
        camera.drag(true, vec2(100., -300.), size);
        assert_eq!((camera.yaw, camera.pitch), (80., -89.));
        camera.drag(true, vec2(-160., 500.), size);
        assert_eq!((camera.yaw, camera.pitch), (0., 89.));
        camera.zoom = 2.;
        camera.drag(false, vec2(150., -200.), size);
        assert_eq!(camera.pan, vec2(0.25, 0.5));
        assert_eq!(position(&camera), Vec3::new(1., 2., -6.));
    }
}
