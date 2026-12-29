//! 3DScene.cpp and 3DBed.cpp. A depth-tested egui_wgpu callback.
use crate::belt_tower::is_prism;
use crate::scene::Scene;
use eframe::{
    egui,
    egui_wgpu::{self, CallbackResources, CallbackTrait},
};
use glam::{Mat4, Vec3};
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
    pub fn build(
        rs: &egui_wgpu::RenderState,
        scene: &Scene,
        revision: u64,
        bed_only: bool,
        wireframe: bool,
        brush: Option<&crate::painting::Brush>,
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
                targets: &[Some(ColorTargetState {
                    blend: Some(BlendState::ALPHA_BLENDING),
                    ..rs.target_format.into()
                })],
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
            size: 80,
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
        // The purge bar of a belt printer shows what is behind it.
        let (bars, parts): (Vec<_>, Vec<_>) =
            scene.model.objects.iter().enumerate().filter(|_| !bed_only).partition(|(_, o)| is_prism(o));
        for (i, o) in parts.into_iter().chain(bars) {
            let clear = is_prism(o);
            let color = if scene.selected.contains(&i) {
                Vec3::new(0.08, 0.85, 0.73)
            } else if !o.printable {
                Vec3::splat(0.48)
            } else {
                Vec3::new(0.93, 0.78, 0.46)
            };
            for inst in &o.instances {
                for vol in &o.volumes {
                    let color = if scene.focus() == Some(vol.id) || scene.focus() == Some(inst.id) {
                        Vec3::new(0.08, 0.85, 0.73)
                    } else if !vol.is_model_part() {
                        match vol.kind {
                            orca_model::ModelVolumeType::NegativeVolume => Vec3::splat(0.38),
                            orca_model::ModelVolumeType::SupportBlocker => Vec3::new(0.9, 0.2, 0.1),
                            orca_model::ModelVolumeType::SupportEnforcer => Vec3::new(0.2, 0.5, 1.),
                            _ => Vec3::new(1., 0.8, 0.1),
                        }
                    } else if !inst.printable {
                        Vec3::splat(0.48)
                    } else if scene.focus().is_some() {
                        Vec3::new(0.93, 0.78, 0.46)
                    } else {
                        color
                    };
                    let transform = inst.transform.compose(vol.transform);
                    let mut draw = |mesh: &orca_mesh::IndexedTriangleSet, color: Vec3| {
                        for f in mesh.indices() {
                            let [a, b, c] = f.map(|v| Vec3::from(transform.transform_point_f32(mesh.vertices()[v])));
                            let normal = (b - a).cross(c - a).normalize_or_zero();
                            let light = 0.46 + 0.54 * normal.dot(Vec3::new(-0.35, -0.45, 0.82)).max(0.);
                            let rgb = color * light;
                            for (p, [u, v]) in [(a, [0., 0.]), (b, [1., 0.]), (c, [0., 1.])] {
                                data.push([
                                    p.x,
                                    p.y,
                                    p.z,
                                    rgb.x,
                                    rgb.y,
                                    rgb.z,
                                    if wireframe { -1. } else { f32::from(clear) * 3. },
                                    u,
                                    v,
                                ]);
                            }
                        }
                    };
                    if let Some(brush) = brush
                        && scene.selected.contains(&i)
                    {
                        let annotation = crate::painting::facets(vol, brush.channel, brush.slot);
                        let selector = orca_model::TriangleSelector::new(&vol.mesh, annotation);
                        for state in 0..=32 {
                            if state == 0 || annotation.uses_state(state) {
                                let tint = match state {
                                    0 => color,
                                    1 => Vec3::new(0.05, 0.27, 0.93),
                                    2 => Vec3::new(0.94, 0.16, 0.06),
                                    n => Vec3::new(n as f32 / 32., 0.4, 0.74),
                                };
                                draw(&selector.get_facets(state), tint);
                            }
                        }
                    } else {
                        draw(&vol.mesh, color);
                    }
                }
            }
        }
        if let Some(section) = brush.and_then(|b| b.section) {
            for o in &scene.model.objects {
                for index in 0..o.instances.len() {
                    for p in section.caps(o, index) {
                        data.push([p.x, p.y, p.z, 0.25, 0.25, 0.25, 2., 0., 0.]);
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
        section: Option<crate::section::Section>,
    ) {
        rs.queue.write_buffer(
            &self.geometry.projection,
            64,
            bytemuck::bytes_of(&section.map_or([0., 0., 0., f32::MAX], |s| s.normal.extend(s.distance).to_array())),
        );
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

#[cfg(test)]
pub fn pick(scene: &Scene, m: Mat4, point: glam::Vec2) -> Option<usize> {
    crate::painting::hit(scene, m, point).map(|h| h.object)
}
