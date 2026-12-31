//! Instanced SegmentTemplate.cpp and OptionTemplate.cpp. Matrices are column-major OpenGL matrices.
use crate::{Frame, Kind, Preview, Rgba, Vertex};
use wgpu::{self as gpu, util::DeviceExt};

pub struct Camera {
    pub view: [f32; 16],
    pub projection: [f32; 16],
    pub eye: [f32; 3],
}
pub struct Scene<'a> {
    pub preview: &'a Preview,
    pub frame: &'a Frame,
    pub camera: &'a Camera,
    pub show_marker: bool,
    /// Nozzle-local basis vectors in plate coordinates, when tilted.
    pub marker_orientation: Option<[[f32; 3]; 3]>,
}
pub struct Renderer {
    clear: gpu::Color,
    format: gpu::TextureFormat,
    pipeline: gpu::RenderPipeline,
    marker: gpu::RenderPipeline,
    shell: gpu::RenderPipeline,
}
const SAMPLES: u32 = 4;

pub struct Surface {
    color: gpu::TextureView,
    depth: gpu::TextureView,
}

pub struct Geometry {
    buffer: gpu::Buffer,
    segments: u32,
    options_end: u32,
    end: u32,
}

/// The corners of a triangle in plate coordinates, and its colour.
pub type Shell = [[f32; 3]; 4];
/// The objects behind the toolpaths.
pub struct Shells {
    buffer: gpu::Buffer,
    count: u32,
}
impl Shells {
    pub fn new(device: &gpu::Device, shells: &[Shell]) -> Option<Self> {
        let count = shells.len() as u32;
        (count > 0).then(|| Self {
            buffer: device.create_buffer_init(&gpu::util::BufferInitDescriptor {
                label: Some("Shells"),
                contents: bytemuck::cast_slice(shells),
                usage: gpu::BufferUsages::VERTEX,
            }),
            count,
        })
    }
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
        let mut data = Vec::with_capacity(f.segments.len() + f.markers.len() + 1);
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
        let options_end = data.len() as u32;
        if self.show_marker
            && let Some(v) = vertices.get(f.visible[1])
        {
            tool_marker(&mut data, v.position, self.marker_orientation);
        }
        (data, segments, options_end)
    }
}
// ToolMarker::init and ViewerImpl::render_tool_marker. The last three
// instance attributes hold per-vertex normals for the arrow.
fn tool_marker(data: &mut Vec<Instance>, position: [f32; 3], orientation: Option<[[f32; 3]; 3]>) {
    const RESOLUTION: usize = 32;
    let rotate = |p: [f32; 3]| {
        orientation.map_or(p, |[x, y, z]| std::array::from_fn(|i| p[0] * x[i] + p[1] * y[i] + p[2] * z[i]))
    };
    let point = |p| {
        let [x, y, z] = rotate(p);
        vector([position[0] + x, position[1] + y, position[2] + z], 0.)
    };
    let up = vector(rotate([0., 0., 1.]), 0.);
    let down = vector(rotate([0., 0., -1.]), 0.);
    let tip = point([0., 0., 0.5]);
    let center = point([0., 0., 12.5]);
    let ring = |i: usize| {
        let (s, c) = (std::f32::consts::TAU / RESOLUTION as f32 * i as f32).sin_cos();
        (point([-2. * s, 2. * c, 4.5]), point([-s, c, 4.5]), point([-s, c, 12.5]), vector(rotate([-s, c, 0.]), 0.))
    };
    let mut triangle = |a, mut b: [f32; 4], c, na, nb, nc| {
        b[3] = 3.;
        data.push([a, b, c, [1., 1., 1., 0.5], na, nb, nc]);
    };
    for i in 0..RESOLUTION {
        let (a, b, c, n) = ring(i);
        let (d, e, f, m) = ring((i + 1) % RESOLUTION);
        triangle(tip, a, d, down, n, m);
        triangle(a, e, d, up, up, up);
        triangle(a, b, e, up, up, up);
        triangle(b, f, e, n, m, m);
        triangle(b, c, f, n, n, m);
        triangle(center, c, f, up, up, up);
    }
}

#[test]
fn tilted_marker_offsets_along_the_nozzle_axis() {
    let mut instances = Vec::new();
    let q = std::f32::consts::FRAC_1_SQRT_2;
    tool_marker(&mut instances, [10., 20., 30.], Some([[1., 0., 0.], [0., q, -q], [0., q, q]]));
    assert_eq!(instances[0][0], [10., 20. + 0.5 * q, 30. + 0.5 * q, 0.]);
    assert_eq!(instances[5][0], [10., 20. + 12.5 * q, 30. + 12.5 * q, 0.]);
    assert_eq!(instances[0][4], [0., -q, -q, 0.]);
}
impl Renderer {
    pub fn new(device: &gpu::Device, format: gpu::TextureFormat) -> Self {
        let module = device.create_shader_module(gpu::include_wgsl!("preview.wgsl"));
        let attrs = gpu::vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Float32x4,3=>Float32x4,4=>Float32x4,5=>Float32x4,6=>Float32x4];
        let shell = gpu::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3,3=>Float32x3];
        let layout = |stride: usize, attributes| gpu::VertexBufferLayout {
            array_stride: stride as u64,
            step_mode: gpu::VertexStepMode::Instance,
            attributes,
        };
        let pipeline = |depth_write_enabled, shells: bool| {
            let (entry, cull_mode, layout) = if shells {
                ("shell", Some(gpu::Face::Back), layout(std::mem::size_of::<Shell>(), &shell[..]))
            } else {
                ("vertex", None, layout(std::mem::size_of::<Instance>(), &attrs[..]))
            };
            device.create_render_pipeline(&gpu::RenderPipelineDescriptor {
                label: Some("G-code preview"),
                layout: None,
                vertex: gpu::VertexState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    buffers: std::slice::from_ref(&layout),
                },
                primitive: gpu::PrimitiveState { cull_mode, ..Default::default() },
                depth_stencil: Some(gpu::DepthStencilState {
                    format: gpu::TextureFormat::Depth32Float,
                    depth_write_enabled,
                    depth_compare: gpu::CompareFunction::Less,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: gpu::MultisampleState { count: SAMPLES, ..Default::default() },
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
                multiview: None,
                cache: None,
            })
        };
        Self {
            pipeline: pipeline(true, false),
            marker: pipeline(false, false),
            shell: pipeline(false, true),
            format,
            clear: gpu::Color::BLACK,
        }
    }
    pub fn overlay(device: &gpu::Device, format: gpu::TextureFormat) -> Self {
        Self { clear: gpu::Color::TRANSPARENT, ..Self::new(device, format) }
    }
    /// Resolve a four-sample color pass into the caller's texture view.
    pub fn draw(
        &self,
        device: &gpu::Device,
        encoder: &mut gpu::CommandEncoder,
        target: &gpu::TextureView,
        size: [u32; 2],
        scene: &Scene<'_>,
    ) {
        let surface = self.surface(device, size);
        let geometry = Self::geometry(device, scene);
        self.draw_prepared(device, encoder, target, &surface, (geometry.as_ref(), None), (scene.camera, [0.; 4]));
    }

    pub fn surface(&self, device: &gpu::Device, size: [u32; 2]) -> Surface {
        let texture = |label, format| {
            device
                .create_texture(&gpu::TextureDescriptor {
                    label: Some(label),
                    size: gpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: SAMPLES,
                    dimension: gpu::TextureDimension::D2,
                    format,
                    usage: gpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Surface {
            color: texture("Preview MSAA", self.format),
            depth: texture("Preview depth", gpu::TextureFormat::Depth32Float),
        }
    }

    pub fn geometry(device: &gpu::Device, scene: &Scene<'_>) -> Option<Geometry> {
        let (data, segments, options_end) = scene.instances();
        if data.is_empty() {
            return None;
        }
        let buffer = device.create_buffer_init(&gpu::util::BufferInitDescriptor {
            label: Some("Preview instances"),
            contents: bytemuck::cast_slice(&data),
            usage: gpu::BufferUsages::VERTEX,
        });
        let end = data.len() as u32;
        Some(Geometry { buffer, segments, options_end, end })
    }

    pub fn draw_prepared(
        &self,
        device: &gpu::Device,
        encoder: &mut gpu::CommandEncoder,
        target: &gpu::TextureView,
        surface: &Surface,
        (geometry, shells): (Option<&Geometry>, Option<(&Shells, f32)>),
        (camera, section): (&Camera, [f32; 4]),
    ) {
        let matrix =
            [camera.view.as_slice(), &camera.projection, &vector(camera.eye, shells.map_or(1., |s| s.1)), &section]
                .concat();
        let uniform = device.create_buffer_init(&gpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&matrix),
            usage: gpu::BufferUsages::UNIFORM,
        });
        let bind = |pipeline: &gpu::RenderPipeline| {
            device.create_bind_group(&gpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[gpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
            })
        };
        let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(gpu::RenderPassColorAttachment {
                view: &surface.color,
                depth_slice: None,
                resolve_target: Some(target),
                ops: gpu::Operations { load: gpu::LoadOp::Clear(self.clear), store: gpu::StoreOp::Discard },
            })],
            depth_stencil_attachment: Some(gpu::RenderPassDepthStencilAttachment {
                view: &surface.depth,
                depth_ops: Some(gpu::Operations { load: gpu::LoadOp::Clear(1.), store: gpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        // Shells come first and leave no depth, so toolpaths always cover them.
        if let Some((shells, _)) = shells {
            pass.set_pipeline(&self.shell);
            pass.set_bind_group(0, &bind(&self.shell), &[]);
            pass.set_vertex_buffer(0, shells.buffer.slice(..));
            pass.draw(0..3, 0..shells.count);
        }
        let Some(g) = geometry else { return };
        pass.set_vertex_buffer(0, g.buffer.slice(..));
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind(&self.pipeline), &[]);
        pass.draw(0..24, 0..g.segments);
        pass.draw(0..96, g.segments..g.options_end);
        if g.options_end < g.end {
            pass.set_pipeline(&self.marker);
            pass.set_bind_group(0, &bind(&self.marker), &[]);
            pass.draw(0..3, g.options_end..g.end);
        }
    }
}
