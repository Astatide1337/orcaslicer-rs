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
    pub fn new(
        rs: &egui_wgpu::RenderState,
        scene: &Scene,
        revision: u64,
        channel: Option<orca_edit::PaintChannel>,
    ) -> Self {
        Self::geometry(rs, scene, revision, false, channel)
    }
    pub fn build(rs: &egui_wgpu::RenderState, scene: &Scene, revision: u64, bed_only: bool) -> Self {
        Self::geometry(rs, scene, revision, bed_only, None)
    }
    fn geometry(
        rs: &egui_wgpu::RenderState,
        scene: &Scene,
        revision: u64,
        bed_only: bool,
        channel: Option<orca_edit::PaintChannel>,
    ) -> Self {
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
                    array_stride: 36,
                    step_mode: VertexStepMode::Vertex,
                    attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x4,2=>Float32x2],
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
        let image = scene.artwork.as_ref().and_then(|a| a.texture.as_ref());
        let texture = device.create_texture_with_data(
            &rs.queue,
            &TextureDescriptor {
                label: Some("Bed"),
                size: Extent3d {
                    width: image.map_or(1, |i| i.width()),
                    height: image.map_or(1, |i| i.height()),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            util::TextureDataOrder::LayerMajor,
            image.map_or(&[0u8; 4][..], |i| i.data()),
        );
        let view = texture.create_view(&Default::default());
        let sampler = device.create_sampler(&SamplerDescriptor {
            min_filter: FilterMode::Linear,
            mag_filter: FilterMode::Linear,
            ..Default::default()
        });
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry { binding: 0, resource: projection.as_entire_binding() },
                BindGroupEntry { binding: 1, resource: BindingResource::TextureView(&view) },
                BindGroupEntry { binding: 2, resource: BindingResource::Sampler(&sampler) },
            ],
        });
        let mut data = Vec::<[f32; 9]>::new();
        let bed = &scene.plates.shapes.bed;
        for (i, plate) in scene.plates.plates.iter().enumerate() {
            if bed_only && i != scene.current {
                continue;
            }
            let [x, y, _] = plate.origin;
            let [w, h, _] = plate.size;
            if let Some(art) = scene.artwork.as_ref()
                && let Some(mesh) = &art.mesh
            {
                let mut offset = Vec3::new((x + w / 2.) as f32, (y + h / 2.) as f32, -0.45);
                if art.bbl
                    && let Some([a, b]) = bed.get(2)
                {
                    offset -= Vec3::new(*a as f32 / 2., *b as f32 / 2., 0.);
                }
                for face in mesh.its().indices() {
                    for &v in face {
                        let p = Vec3::from(mesh.its().vertices()[v]) + offset;
                        data.push([p.x, p.y, p.z, 0.17, 0.19, 0.20, 0., 0., 0.]);
                    }
                }
            }
            for i in 2..bed.len() {
                for [a, b] in [bed[0], bed[i - 1], bed[i]] {
                    data.push([
                        (x + a) as f32,
                        (y + b) as f32,
                        -0.04,
                        0.23,
                        0.26,
                        0.27,
                        1.,
                        (a / w) as f32,
                        1. - (b / h) as f32,
                    ]);
                }
            }
        }
        for (i, o) in scene.model.objects.iter().enumerate().filter(|_| !bed_only) {
            let color =
                if scene.selected.contains(&i) { Vec3::new(0.08, 0.85, 0.73) } else { Vec3::new(0.93, 0.78, 0.46) };
            for inst in &o.instances {
                for v in o.volumes.iter().filter(|v| v.is_model_part()) {
                    let world = inst.transform.compose(v.transform);
                    let mut emit = |mesh: &orca_mesh::IndexedTriangleSet, rgb: Vec3| {
                        for f in mesh.indices() {
                            let [a, b, c] = f.map(|v| {
                                Vec3::from(world.transform_point(mesh.vertices()[v].map(f64::from)).map(|x| x as f32))
                            });
                            let normal = (b - a).cross(c - a).normalize_or_zero();
                            let light = 0.46 + 0.54 * normal.dot(Vec3::new(-0.35, -0.45, 0.82)).max(0.);
                            let rgb = rgb * light;
                            for p in [a, b, c] {
                                data.push([p.x, p.y, p.z, rgb.x, rgb.y, rgb.z, 0., 0., 0.]);
                            }
                        }
                    };
                    use orca_edit::PaintChannel::*;
                    let paint = channel.map(|ch| match ch {
                        Support => &v.supported_facets,
                        Seam => &v.seam_facets,
                        Colour => &v.mmu_segmentation_facets,
                        FuzzySkin => &v.fuzzy_skin_facets,
                    });
                    if let Some(paint) = paint.filter(|p| !p.is_empty()) {
                        let sel = orca_model::TriangleSelector::new(&v.mesh, paint);
                        for state in 0..=32 {
                            if sel.has_facets(state) {
                                let rgb = match state {
                                    0 => color,
                                    1 => Vec3::new(0.16, 0.46, 1.),
                                    2 => Vec3::new(1., 0.24, 0.22),
                                    n => Vec3::new(
                                        (n * 7 % 17) as f32 / 17.,
                                        (n * 5 % 13) as f32 / 13.,
                                        (n * 3 % 11) as f32 / 11.,
                                    ),
                                };
                                emit(&sel.get_facets(state), rgb);
                            }
                        }
                    } else {
                        emit(&v.mesh, color)
                    }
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
