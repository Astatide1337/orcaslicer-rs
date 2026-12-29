//! 3DScene.cpp and 3DBed.cpp. A depth-tested egui_wgpu callback.
use crate::scene::Scene;
use eframe::{
    egui,
    egui_wgpu::{self, CallbackResources, CallbackTrait},
};
use glam::{Mat4, Vec2, Vec3};
use wgpu::{util::DeviceExt, *};

struct Geometry {
    vertices: Buffer,
    count: u32,
    projection: Buffer,
    group: BindGroup,
    pipeline: RenderPipeline,
}
pub struct View {
    pub revision: u64,
    geometry: Geometry,
}
impl View {
    pub fn new(rs: &egui_wgpu::RenderState, scene: &Scene, revision: u64) -> Self {
        let device = &rs.device;
        let shader = device.create_shader_module(include_wgsl!("view.wgsl"));
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("Prepare"),
            layout: None,
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[VertexBufferLayout {
                    array_stride: 28,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x4],
                }],
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(rs.target_format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: Some(DepthStencilState {
                format: TextureFormat::Depth24Plus,
                depth_write_enabled: true,
                depth_compare: CompareFunction::Less,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let projection = device.create_buffer(&BufferDescriptor {
            label: None,
            size: 64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[BindGroupEntry { binding: 0, resource: projection.as_entire_binding() }],
        });
        let mut data = Vec::<[f32; 7]>::new();
        let bed = &scene.plates.shapes.bed;
        for plate in &scene.plates.plates {
            let [x, y, _] = plate.origin;
            for i in 2..bed.len() {
                for [a, b] in [bed[0], bed[i - 1], bed[i]] {
                    data.push([(x + a) as f32, (y + b) as f32, -0.01, 0.23, 0.26, 0.27, 1.]);
                }
            }
        }
        for (i, o) in scene.model.objects.iter().enumerate() {
            let mesh = o.mesh();
            let color =
                if scene.selected.contains(&i) { Vec3::new(0.08, 0.85, 0.73) } else { Vec3::new(0.93, 0.78, 0.46) };
            for f in mesh.indices() {
                let [a, b, c] = f.map(|v| Vec3::from(mesh.vertices()[v]));
                let normal = (b - a).cross(c - a).normalize_or_zero();
                let light = 0.46 + 0.54 * normal.dot(Vec3::new(-0.35, -0.45, 0.82)).max(0.);
                let rgb = color * light;
                for p in [a, b, c] {
                    data.push([p.x, p.y, p.z, rgb.x, rgb.y, rgb.z, 0.]);
                }
            }
        }
        let vertices = device.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&data),
            usage: BufferUsages::VERTEX,
        });
        Self { revision, geometry: Geometry { vertices, count: data.len() as u32, projection, group, pipeline } }
    }
    pub fn paint(
        self: &std::sync::Arc<Self>,
        rs: &egui_wgpu::RenderState,
        p: &egui::Painter,
        rect: egui::Rect,
        m: Mat4,
    ) {
        rs.queue.write_buffer(&self.geometry.projection, 0, bytemuck::cast_slice(&m.to_cols_array()));
        p.add(egui_wgpu::Callback::new_paint_callback(rect, Draw(self.clone())));
    }
}
struct Draw(std::sync::Arc<View>);
impl CallbackTrait for Draw {
    fn paint(&self, _: egui::PaintCallbackInfo, pass: &mut RenderPass<'static>, _: &CallbackResources) {
        let g = &self.0.geometry;
        pass.set_pipeline(&g.pipeline);
        pass.set_bind_group(0, &g.group, &[]);
        pass.set_vertex_buffer(0, g.vertices.slice(..));
        pass.draw(0..g.count, 0..1);
    }
}

pub fn pick(scene: &Scene, m: Mat4, point: Vec2) -> Option<usize> {
    let mut nearest = 1.;
    let mut found = None;
    for (i, o) in scene.model.objects.iter().enumerate() {
        let mesh = o.mesh();
        for f in mesh.indices() {
            let [a, b, c] = f.map(|v| m.project_point3(Vec3::from(mesh.vertices()[v])));
            let (u, v, w) = ((b - a).truncate(), (c - a).truncate(), point - a.truncate());
            let d = u.perp_dot(v);
            let (s, t) = (w.perp_dot(v) / d, u.perp_dot(w) / d);
            let z = a.z + s * (b.z - a.z) + t * (c.z - a.z);
            if s >= 0. && t >= 0. && s + t <= 1. && (0.0..nearest).contains(&z) {
                nearest = z;
                found = Some(i);
            }
        }
    }
    found
}
