//! Instanced SegmentTemplate.cpp and OptionTemplate.cpp. Matrices are column-major OpenGL matrices.
use crate::{Frame, Kind, Preview, Rgba, Vertex};
use wgpu::{self as gpu, util::DeviceExt};
#[cfg(not(feature = "render"))]
use wgpu_desktop as wgpu;

pub struct Camera {
    pub view: [f32; 16],
    pub projection: [f32; 16],
    pub eye: [f32; 3],
}
pub struct Scene<'a> {
    pub preview: &'a Preview,
    pub frame: &'a Frame,
    pub camera: &'a Camera,
    /// Model triangles in plate coordinates.
    pub shells: &'a [[[f32; 3]; 3]],
    pub show_marker: bool,
}
pub struct Renderer {
    pipeline: gpu::RenderPipeline,
}
type Instance = [[f32; 4]; 7];
fn vector([x, y, z]: [f32; 3], w: f32) -> [f32; 4] {
    [x, y, z, w]
}
fn position(v: &Vertex) -> [f32; 3] {
    let mut p = v.position;
    if v.kind == Kind::Extrude {
        p[2] -= 0.5 * v.height;
    }
    p
}
fn shape(v: &Vertex) -> [f32; 2] {
    if matches!(v.kind, Kind::Travel | Kind::Wipe) { [0.1; 2] } else { [v.height, v.width] }
}
fn rgba(c: Rgba) -> [f32; 4] {
    c.map(|x| x as f32 * (1. / 255.))
}
fn neighbor(vertices: &[Vertex], i: usize, step: isize) -> [f32; 4] {
    let a = &vertices[i];
    for k in 1..=2 {
        let Some(b) = i.checked_add_signed(k * step).and_then(|j| vertices.get(j)) else { break };
        if a.kind != b.kind {
            break;
        }
        if a.position != b.position {
            return vector(position(b), 1.);
        }
    }
    [0.; 4]
}
impl Scene<'_> {
    fn instances(&self) -> (Vec<Instance>, u32, u32) {
        let vertices = &self.preview.vertices;
        let f = self.frame;
        let color = |i: usize| {
            let mut c = f.colors[i];
            if (vertices[i].layer_id as usize) < f.grey_below && !(self.preview.spiral && i == f.enabled[0]) {
                c[..3].fill(64);
            }
            rgba(c)
        };
        let mut data = Vec::with_capacity(f.segments.len() + f.markers.len() + self.shells.len() + 1);
        for &i in &f.segments {
            let (a, b) = (&vertices[i], &vertices[i + 1]);
            let [h, w] = shape(a);
            let [h2, w2] = shape(b);
            data.push([
                vector(position(a), if a.kind == Kind::Wipe { 0.05 } else { 0. }),
                vector(position(b), 0.),
                [h, w, h2, w2],
                color(i),
                color(i + 1),
                neighbor(vertices, i, -1),
                neighbor(vertices, i + 1, 1),
            ]);
        }
        let segments = data.len() as u32;
        let mut diamond = |p: [f32; 3], h: f32, w: f32, c: Rgba| {
            data.push([vector(p, 0.1), [0., 0., 0., 1.], [h, w, 0., 0.], rgba(c), [0.; 4], [0.; 4], [0.; 4]]);
        };
        for &i in &f.markers {
            let v = &vertices[i];
            let mut p = v.position;
            p[2] -= 0.5 * v.height;
            diamond(p, 1.5 * v.height, 1.5 * v.width, f.colors[i]);
        }
        if self.show_marker
            && let Some(v) = vertices.get(f.visible[1])
        {
            let mut p = v.position;
            p[2] += 2.;
            diamond(p, 4., 2., [255, 156, 20, 255]);
        }
        let options_end = data.len() as u32;
        for &[a, b, c] in self.shells {
            data.push([vector(a, 0.), vector(b, 2.), vector(c, 0.), [0.8, 0.8, 0.8, 0.25], [0.; 4], [0.; 4], [0.; 4]]);
        }
        (data, segments, options_end)
    }
}
impl Renderer {
    pub fn new(device: &gpu::Device, format: gpu::TextureFormat) -> Self {
        let module = device.create_shader_module(gpu::include_wgsl!("preview.wgsl"));
        let attrs = gpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4,4=>Float32x4,5=>Float32x4,6=>Float32x4];
        let layout = gpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Instance>() as u64,
            step_mode: gpu::VertexStepMode::Instance,
            attributes: &attrs,
        };
        let pipeline = device.create_render_pipeline(&gpu::RenderPipelineDescriptor {
            label: Some("G-code preview"),
            layout: None,
            vertex: gpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                #[cfg(feature = "render")]
                buffers: &[Some(layout)],
                #[cfg(not(feature = "render"))]
                buffers: &[layout],
            },
            primitive: Default::default(),
            depth_stencil: Some(gpu::DepthStencilState {
                format: gpu::TextureFormat::Depth32Float,
                #[cfg(feature = "render")]
                depth_write_enabled: Some(true),
                #[cfg(not(feature = "render"))]
                depth_write_enabled: true,
                #[cfg(not(feature = "render"))]
                depth_compare: gpu::CompareFunction::Less,
                #[cfg(feature = "render")]
                depth_compare: Some(gpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(gpu::FragmentState {
                module: &module,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(gpu::ColorTargetState {
                    format,
                    blend: Some(gpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: gpu::ColorWrites::ALL,
                })],
            }),
            #[cfg(feature = "render")]
            multiview_mask: None,
            #[cfg(not(feature = "render"))]
            multiview: None,
            cache: None,
        });
        Self { pipeline }
    }
    /// Record a single-sample color pass into the caller's texture view.
    pub fn draw(
        &self,
        device: &gpu::Device,
        encoder: &mut gpu::CommandEncoder,
        target: &gpu::TextureView,
        size: [u32; 2],
        scene: &Scene<'_>,
    ) {
        let depth = device
            .create_texture(&gpu::TextureDescriptor {
                label: Some("Preview depth"),
                size: gpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: gpu::TextureDimension::D2,
                format: gpu::TextureFormat::Depth32Float,
                usage: gpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let camera = scene.camera;
        let matrix = [camera.view.as_slice(), &camera.projection, &vector(camera.eye, 1.)].concat();
        let uniform = device.create_buffer_init(&gpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&matrix),
            usage: gpu::BufferUsages::UNIFORM,
        });
        let group = device.create_bind_group(&gpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[gpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(gpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: gpu::Operations { load: gpu::LoadOp::Clear(gpu::Color::BLACK), store: gpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(gpu::RenderPassDepthStencilAttachment {
                view: &depth,
                depth_ops: Some(gpu::Operations { load: gpu::LoadOp::Clear(1.), store: gpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        let (data, n, m) = scene.instances();
        if data.is_empty() {
            return;
        }
        let buffer = device.create_buffer_init(&gpu::util::BufferInitDescriptor {
            label: Some("Preview instances"),
            contents: bytemuck::cast_slice(&data),
            usage: gpu::BufferUsages::VERTEX,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..24, 0..n);
        pass.draw(0..96, n..m);
        pass.draw(0..3, m..data.len() as u32);
    }
}
