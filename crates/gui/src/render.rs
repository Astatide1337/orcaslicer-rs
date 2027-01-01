//! 3DScene.cpp and 3DBed.cpp. A depth-tested egui_wgpu callback.
use crate::belt_tower::is_prism;
use crate::scene::Scene;
use eframe::{
    egui,
    egui_wgpu::{self, CallbackResources, CallbackTrait},
};
use glam::{Mat3, Mat4, Vec3, Vec4};
use orca_config::enums::ImexVizTheme;
use orca_edit::PaintChannel;
use orca_geometry::{ExPolygon, Point, Polygon, Safety, intersection_ex_by_piece};
use orca_mesh::IndexedTriangleSet;
use orca_model::{FacetsAnnotation, TriangleSelector};
use std::sync::Arc;
use wgpu::{util::DeviceExt, *};

/// `PartPlate::generate_exclude_polygon`: the part of a bed that nothing may cover. A rectangle has round corners.
fn excluded_area(area: &[[f64; 2]], plate: &orca_plates::PartPlate) -> Polygon {
    use std::f64::consts::FRAC_PI_2;
    let mut points = area.to_vec();
    if let [a, b, c, d] = *area {
        let corners = [(a, [1., 1.], 2.), (b, [-1., 1.], 3.), (c, [-1., -1.], 0.), (d, [1., -1.], 1.)];
        points.clear();
        for (corner, inward, quarter) in corners {
            points.extend((0..8).map(|i| {
                let (y, x) = (FRAC_PI_2 * (quarter + f64::from(i) / 7.)).sin_cos();
                [corner[0] + inward[0] + x, corner[1] + inward[1] + y]
            }));
        }
    }
    let place = |p: [f64; 2]| Point::new_scale(plate.scale, p[0] + plate.origin[0], p[1] + plate.origin[1]);
    let mut contour = Polygon { points: points.into_iter().map(place).collect() };
    if contour.area() < 0. {
        contour.points.reverse();
    }
    contour
}

#[test]
fn an_excluded_corner_has_round_corners() {
    let plate = orca_plates::PartPlate::new(1, [300., 0., 0.], [256., 256., 250.], &Default::default());
    let area = excluded_area(&[[0., 0.], [18., 0.], [18., 28.], [0., 28.]], &plate);
    assert_eq!(area.points.len(), 32);
    let covered = area.area() * plate.scale.unscaled(1).powi(2);
    assert!((covered - (18. * 28. - 4. + 3.12)).abs() < 0.02, "{covered}");
    let x = area.points.iter().map(|p| p.x);
    assert_eq!((x.clone().min(), x.max()), (Some(plate.scale.scaled(300.)), Some(plate.scale.scaled(318.))));
    assert!(excluded_area(&[], &plate).points.is_empty());
}

fn plate_vertices(
    data: &mut Vec<[f32; 9]>,
    plate: &orca_plates::PartPlate,
    shapes: &orca_plates::Shapes,
    artwork: Option<&crate::bed::Artwork>,
    current: bool,
    model: bool,
) {
    // Bed3D has one position, the one of the current plate, and PartPlate::render_logo is for the chosen plate alone.
    let artwork = artwork.filter(|_| current);
    if let Some(art) = artwork.filter(|_| model)
        && let Some(mesh) = &art.mesh
    {
        // Bed3D::update_model_offset centers the model on the printable
        // bounds. The origin can be anywhere, including the middle of the bed.
        let [x, y, _] = plate.volume.bbox.center();
        let mut offset = Vec3::new(x as f32, y as f32, -0.45);
        if art.bbl
            && let Some([a, b]) = shapes.bed.get(2)
        {
            offset -= Vec3::new(*a as f32 / 2., *b as f32 / 2., 0.);
        }
        for face in mesh.its().indices() {
            let corners = face.map(|v| Vec3::from(mesh.its().vertices()[v]) + offset);
            // The shader gives it its colour and light, so its normal is in place of the colour.
            let n = (corners[1] - corners[0]).cross(corners[2] - corners[0]).normalize_or_zero();
            for p in corners {
                data.push([p.x, p.y, p.z, n.x, n.y, n.z, 0., 0., 0.]);
            }
        }
    }
    // Bed3D::update_bed_triangles uses the translated contour, including
    // concave cutouts. Normalize the texture over the resulting triangles.
    if plate.volume.polygon.points.len() < 3 {
        return;
    }
    let outline = ExPolygon { contour: plate.volume.polygon.clone(), holes: vec![] };
    let triangles = orca_geometry::triangulate_expolygons_2f(&[outline], false, plate.scale);
    let Some(&first) = triangles.first() else { return };
    let (mut min, mut max) = (first, first);
    for p in &triangles {
        for axis in 0..2 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let (w, h) = (max[0] - min[0], max[1] - min[1]);
    if w <= 0. || h <= 0. {
        return;
    }
    // `Bed_2D::calculate_grid_step`
    let step = match w.min(h) {
        side if side >= 6000. => 100.,
        side if side >= 1200. => 50.,
        side if side >= 600. => 20.,
        _ => 10.,
    };
    // 1 is the chosen plate, and 2 its grid alone, without the bed.
    let chosen = if current { 2. - f32::from(model) } else { 0. };
    for [x, y] in triangles {
        let u = (x - min[0]) * w.recip();
        let v = 1. - (y - min[1]) * h.recip();
        // In place of a colour: the lines of the grid from the origin, and how the plate is drawn
        let [dx, dy] = [x - plate.origin[0] as f32, y - plate.origin[1] as f32].map(|v| v / step);
        let mode = if artwork.is_some_and(|a| a.area.is_none() && a.texture.is_some()) { 1. } else { 1.1 };
        data.push([x, y, -0.04, dx, dy, chosen, mode, u, v]);
    }
    let contour = excluded_area(&shapes.excluded, plate);
    if contour.points.len() >= 3 {
        for [x, y] in
            orca_geometry::triangulate_expolygons_2f(&[ExPolygon { contour, holes: vec![] }], false, plate.scale)
        {
            let [dx, dy] = [x - plate.origin[0] as f32, y - plate.origin[1] as f32].map(|v| v / step);
            data.push([x, y, -0.03, dx, dy, chosen, 1.28, 0.5, 0.5]);
        }
    }
    if let Some([left, low, right, high]) = artwork.filter(|a| a.texture.is_some()).and_then(|a| a.area) {
        let [x, y] = [plate.origin[0] as f32, plate.origin[1] as f32];
        for (u, v) in [(0., 0.), (1., 1.), (1., 0.), (0., 0.), (0., 1.), (1., 1.)] {
            let at = [x + left + (right - left) * u, y + high - (high - low) * v];
            data.push([at[0], at[1], -0.02, 0., 0., 0., 1.25, u, v]);
        }
    }
}

#[test]
fn artwork_follows_the_printable_bounds_on_offset_plates() {
    use orca_plates::{PartPlate, Shapes};
    let triangle = IndexedTriangleSet::new(vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]], vec![[0, 1, 2]]).unwrap();
    let mut art = crate::bed::Artwork {
        mesh: Some(orca_mesh::TriangleMesh::new(triangle)),
        texture: None,
        area: None,
        bbl: false,
    };
    for (min, bbl, center) in
        [([-130., -130.], false, [350., -310.]), ([-10., 20.], false, [470., -160.]), ([0., 0.], true, [350., -310.])]
    {
        let [a, b] = min;
        let shape =
            Shapes { bed: vec![[a, b], [a + 260., b], [a + 260., b + 260.], [a, b + 260.]], ..Shapes::default() };
        let plate = PartPlate::new(1, [350., -310., 0.], [260., 260., 200.], &shape);
        art.bbl = bbl;
        let mut data = vec![];
        plate_vertices(&mut data, &plate, &shape, Some(&art), true, true);
        assert_eq!(data[0][..2], center);
        assert_eq!(data[3][7..], [0., 1.]);
        assert_eq!(data[5][7..], [1., 0.]);
    }
}

/// The most filaments that paint can name.
pub const MAX_SLOTS: u8 = 32;

/// Triangles of one buffer. The smallest limit of a device is 256 MB.
const PIECE: usize = 1_000_000;
/// The size of `Camera` in the shader.
const UNIFORMS: u64 = 144;
/// How many samples smooth the edges, as in `OpenGLManager`.
pub const SAMPLES: u32 = 4;
/// What the canvas menu switches on and off.
#[derive(Clone, Copy, PartialEq)]
pub struct Shown {
    pub grid: bool,
    pub axes: bool,
    /// Faces whose normal points further down than this are marked.
    pub overhangs: Option<f32>,
}
impl Default for Shown {
    fn default() -> Self {
        Self { grid: true, axes: true, overhangs: None }
    }
}
/// What a view shows besides the scene.
#[derive(Clone, Copy, Default)]
pub struct Extra<'a> {
    pub section: Option<crate::section::Section>,
    pub shown: Shown,
    /// Lines with the depth of the scene, and their colours.
    pub lines: &'a [(Vec3, Vec<[Vec3; 2]>)],
    /// Triangles that go over the parts, with their depth.
    pub faces: &'a [Corner],
    /// The normal of the plane that cuts the object in two colours, and where it is on it. Nothing for no normal.
    pub split: [f32; 4],
}
/// Uniform data of a part starts at multiples of this.
const STEP: u64 = 256;

/// What belongs to the device and outlives a view.
struct Shared {
    flat: RenderPipeline,
    parts: RenderPipeline,
    lines: RenderPipeline,
    layouts: [BindGroupLayout; 2],
    sampler: Sampler,
    artwork: Option<(Option<Arc<crate::bed::Artwork>>, TextureView)>,
    shapes: Vec<Shape>,
    /// Counts the views, to tell which shapes went out of use.
    turn: u64,
}
/// The triangles of a mesh, or of one of its painted states, before they are placed.
struct Shape {
    mesh: Arc<IndexedTriangleSet>,
    paint: Option<(FacetsAnnotation, u8)>,
    pieces: Arc<Vec<(Buffer, u32)>>,
    used: u64,
}
impl Shared {
    fn new(rs: &egui_wgpu::RenderState) -> Self {
        let device = &rs.device;
        let shader = device.create_shader_module(include_wgsl!("view.wgsl"));
        let entry = |binding, visibility, ty| BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let uniform = |dynamic, size| BindingType::Buffer {
            ty: BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: BufferSize::new(size),
        };
        let layout =
            |entries: &[_]| device.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries });
        let view = layout(&[
            entry(0, ShaderStages::VERTEX_FRAGMENT, uniform(false, UNIFORMS)),
            entry(
                1,
                ShaderStages::FRAGMENT,
                BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
            ),
            entry(2, ShaderStages::FRAGMENT, BindingType::Sampler(SamplerBindingType::Filtering)),
        ]);
        let part = layout(&[entry(0, ShaderStages::VERTEX, uniform(true, 128))]);
        let pipeline = |groups: &[&BindGroupLayout], entry_point, buffer| {
            let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: groups,
                push_constant_ranges: &[],
            });
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some("Prepare"),
                layout: Some(&layout),
                vertex: VertexState {
                    module: &shader,
                    entry_point: Some(entry_point),
                    compilation_options: Default::default(),
                    buffers: &[buffer],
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
                multisample: MultisampleState { count: SAMPLES, ..Default::default() },
                multiview: None,
                cache: None,
            })
        };
        let vertex = |array_stride, attributes| VertexBufferLayout {
            array_stride,
            step_mode: VertexStepMode::Vertex,
            attributes,
        };
        Self {
            flat: pipeline(&[&view], "vs", vertex(36, &vertex_attr_array![0=>Float32x3,1=>Float32x4,2=>Float32x2])),
            parts: pipeline(&[&view, &part], "vs_part", vertex(24, &vertex_attr_array![0=>Float32x3,1=>Float32x3])),
            // The corners of the lines are on the screen already.
            lines: pipeline(&[&view], "vs_line", vertex(28, &vertex_attr_array![0=>Float32x4,1=>Float32x3])),
            layouts: [view, part],
            sampler: device.create_sampler(&SamplerDescriptor {
                min_filter: FilterMode::Linear,
                mag_filter: FilterMode::Linear,
                mipmap_filter: FilterMode::Linear,
                anisotropy_clamp: 16,
                ..Default::default()
            }),
            artwork: None,
            shapes: vec![],
            turn: 0,
        }
    }
    fn texture(&mut self, rs: &egui_wgpu::RenderState, scene: &Scene) -> TextureView {
        let same = |a: &Option<Arc<_>>, b: &Option<Arc<_>>| a.as_ref().map(Arc::as_ptr) == b.as_ref().map(Arc::as_ptr);
        if let Some((_, view)) = self.artwork.as_ref().filter(|a| same(&a.0, &scene.artwork)) {
            return view.clone();
        }
        let image = scene.artwork.as_ref().and_then(|a| a.texture.as_ref());
        let (data, levels) = image.map_or((vec![0; 4], 1), smaller_copies);
        let texture = rs.device.create_texture_with_data(
            &rs.queue,
            &TextureDescriptor {
                label: Some("Bed"),
                size: Extent3d {
                    width: image.map_or(1, |i| i.width()),
                    height: image.map_or(1, |i| i.height()),
                    depth_or_array_layers: 1,
                },
                mip_level_count: levels,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: TextureFormat::Rgba8Unorm,
                usage: TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            util::TextureDataOrder::LayerMajor,
            &data,
        );
        let view = texture.create_view(&Default::default());
        self.artwork = Some((scene.artwork.clone(), view.clone()));
        view
    }
    fn shape(
        &mut self,
        device: &Device,
        mesh: &Arc<IndexedTriangleSet>,
        paint: Option<(&FacetsAnnotation, u8)>,
        facets: impl FnOnce() -> IndexedTriangleSet,
    ) -> Arc<Vec<(Buffer, u32)>> {
        let turn = self.turn;
        let known = self
            .shapes
            .iter_mut()
            .find(|s| Arc::ptr_eq(&s.mesh, mesh) && s.paint.as_ref().map(|p| (&p.0, p.1)) == paint);
        if let Some(s) = known {
            s.used = turn;
            return s.pieces.clone();
        }
        let facets = paint.is_some().then(facets);
        let source = facets.as_ref().unwrap_or(mesh);
        let pieces = source.indices().chunks(PIECE).map(|faces| {
            let mut data = Vec::<[[f32; 3]; 2]>::with_capacity(faces.len() * 3);
            for f in faces {
                let [a, b, c] = f.map(|v| Vec3::from(source.vertices()[v]));
                let normal = (b - a).cross(c - a).normalize_or_zero();
                data.extend([a, b, c].map(|p| [p.into(), normal.into()]));
            }
            (device.create_buffer_init(&vertices(bytemuck::cast_slice(&data))), data.len() as u32)
        });
        let pieces = Arc::new(pieces.collect::<Vec<_>>());
        let paint = paint.map(|p| (p.0.clone(), p.1));
        self.shapes.push(Shape { mesh: mesh.clone(), paint, pieces: pieces.clone(), used: turn });
        pieces
    }
}
/// The picture and its halves down to a single pixel, for `create_texture_with_data`.
fn smaller_copies(image: &resvg::tiny_skia::Pixmap) -> (Vec<u8>, u32) {
    let (mut w, mut h) = (image.width() as usize, image.height() as usize);
    let mut data = image.data().to_vec();
    let (mut start, mut levels) = (0, 1);
    while w.max(h) > 1 {
        let (wide, tall) = ((w / 2).max(1), (h / 2).max(1));
        let end = data.len();
        data.reserve(wide * tall * 4);
        for y in 0..tall {
            for x in 0..wide {
                let at = |dx: usize, dy: usize| start + (((2 * y + dy).min(h - 1)) * w + (2 * x + dx).min(w - 1)) * 4;
                let from = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                for c in 0..4 {
                    let sum: u32 = from.iter().map(|i| u32::from(data[i + c])).sum();
                    data.push(((sum + 2) / 4) as u8);
                }
            }
        }
        (start, w, h) = (end, wide, tall);
        levels += 1;
    }
    (data, levels)
}
#[test]
fn smaller_copies_end_with_the_mean_of_the_picture() {
    let mut image = resvg::tiny_skia::Pixmap::new(4, 2).unwrap();
    for (i, v) in image.data_mut().iter_mut().enumerate() {
        *v = if i / 4 % 4 < 2 { 100 } else { 200 };
    }
    let (data, levels) = smaller_copies(&image);
    assert_eq!(levels, 3);
    assert_eq!(data.len(), (8 + 2 + 1) * 4);
    assert_eq!(data[32..], [[100u8; 4], [200; 4], [150; 4]].concat());
}
/// `Bed3D::Axes`: a thin cylinder along each axis from the origin.
fn axes(data: &mut Vec<Corner>, [wide, deep]: [f64; 2]) {
    let length = 0.1 * wide.min(deep) as f32;
    for (axis, color) in [(Vec3::X, [255., 60., 91.]), (Vec3::Y, [100., 200., 24.]), (Vec3::Z, [47., 136., 233.])] {
        let (a, b) = (axis.any_orthonormal_vector() * length / 75., axis.cross(axis.any_orthonormal_vector()));
        let b = b * length / 75.;
        let rim = |i: usize| {
            let (sin, cos) = (i as f32 * std::f32::consts::TAU / 16.).sin_cos();
            a * cos + b * sin
        };
        let end = axis * length;
        for i in 0..16 {
            let (p, q) = (rim(i), rim(i + 1));
            for v in [p, q, q + end, p, q + end, p + end, end, p + end, q + end] {
                data.push([v.x, v.y, v.z - 0.04, color[0] / 255., color[1] / 255., color[2] / 255., 5., 0., 0.]);
            }
        }
    }
}
fn vertices(contents: &[u8]) -> util::BufferInitDescriptor<'_> {
    util::BufferInitDescriptor { label: None, contents, usage: BufferUsages::VERTEX }
}

/// A part as `view.wgsl` reads it.
struct Part {
    place: Mat4,
    turn: [Vec4; 3],
    color: Vec4,
}

struct Geometry {
    /// The plates, and what comes last because it shows other things behind it.
    flat: Buffer,
    /// Vertices of the plates, and of everything flat.
    counts: [u32; 2],
    parts: Vec<Arc<Vec<(Buffer, u32)>>>,
    places: Option<BindGroup>,
    projection: Buffer,
    group: BindGroup,
    pipelines: [RenderPipeline; 3],
}
pub struct View {
    pub revision: u64,
    geometry: Geometry,
    pub plate: usize,
    pub only: Option<(usize, usize)>,
    pub alone: bool,
    pub ghosts: Vec<(i32, orca_geometry::BoundingBoxf3)>,
}
#[derive(Default)]
pub(super) struct PrepareView {
    pub wireframe: bool,
    pub preview_wireframe: Option<usize>,
    pub axes: bool,
    pub focus: bool,
    /// `InstancesHider`: the one copy that a tool shows, without what is below the plate
    pub only: Option<(usize, usize)>,
    /// `toggle_selected_volume_visibility`: the other objects are hidden
    pub alone: bool,
    /// `force_native_color`: selected objects do not stand out
    pub native: bool,
    /// The objects are the pieces of a cut, and the selected ones are from above it.
    pub halves: bool,
}

pub(super) fn focused_instance(scene: &Scene, object: usize, instance: usize) -> bool {
    scene.selected.contains(&object) || scene.plates.find_instance((object, instance)) == Some(scene.current)
}

impl View {
    pub fn build(
        rs: &egui_wgpu::RenderState,
        scene: &Scene,
        revision: u64,
        bed_only: bool,
        wireframe: bool,
        brush: Option<&crate::painting::Brush>,
        show_axes: bool,
    ) -> Self {
        Self::build_scene(
            rs,
            scene,
            revision,
            bed_only,
            brush,
            PrepareView {
                wireframe,
                axes: show_axes,
                focus: false,
                only: None,
                alone: false,
                native: false,
                halves: false,
                preview_wireframe: None,
            },
        )
    }
    /// The Design canvas: the current plate, when it shows, and the bodies of the recipe.
    pub(crate) fn design(rs: &egui_wgpu::RenderState, scene: &Scene, bed: bool, faces: &[DesignFace]) -> Self {
        let mut view = Self::build(rs, scene, 0, true, false, None, false);
        let mut data = Vec::new();
        if bed {
            let plate = &scene.plates.plates[scene.current];
            plate_vertices(&mut data, plate, &scene.plates.shapes, scene.artwork.as_deref(), true, true);
        }
        let plates = data.len() as u32;
        for &(corners, color, alpha) in faces {
            data.extend(face(corners, color, alpha));
        }
        view.geometry.flat = rs.device.create_buffer_init(&vertices(bytemuck::cast_slice(&data)));
        view.geometry.counts = [plates, data.len() as u32];
        view
    }
    pub(super) fn build_scene(
        rs: &egui_wgpu::RenderState,
        scene: &Scene,
        revision: u64,
        bed_only: bool,
        brush: Option<&crate::painting::Brush>,
        options: PrepareView,
    ) -> Self {
        let device = &rs.device;
        let resources = &mut rs.renderer.write().callback_resources;
        let shared = resources.entry::<Shared>().or_insert_with(|| Shared::new(rs));
        let projection = device.create_buffer(&BufferDescriptor {
            label: None,
            size: UNIFORMS,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let texture = shared.texture(rs, scene);
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &shared.layouts[0],
            entries: &[
                BindGroupEntry { binding: 0, resource: projection.as_entire_binding() },
                BindGroupEntry { binding: 1, resource: BindingResource::TextureView(&texture) },
                BindGroupEntry { binding: 2, resource: BindingResource::Sampler(&shared.sampler) },
            ],
        });
        let mut data = Vec::<[f32; 9]>::new();
        let shapes = &scene.plates.shapes;
        for (i, plate) in scene.plates.plates.iter().enumerate() {
            if (bed_only || options.focus) && i != scene.current {
                continue;
            }
            // `GLCanvas3D::is_bed_visible`: the bed would cover what is below the plate.
            plate_vertices(&mut data, plate, shapes, scene.artwork.as_deref(), i == scene.current, brush.is_none());
        }
        if options.axes && brush.is_none() {
            axes(&mut data, [scene.plates.size[0], scene.plates.size[1]]);
        }
        let plates = data.len() as u32;
        // What shows other parts behind it comes last.
        let (mut solid, mut clear) = (vec![], vec![]);
        shared.turn += u64::from(!bed_only);
        let colors = Filaments::new(scene);
        let objects = scene.model.objects.iter().enumerate();
        for (i, o) in objects.filter(|(i, _)| !bed_only && (!options.alone || scene.selected.contains(i))) {
            for (instance, inst) in o.instances.iter().enumerate() {
                if options.focus && !focused_instance(scene, i, instance)
                    || options.only.is_some_and(|only| only != (i, instance))
                {
                    continue;
                }
                for (volume, vol) in o.volumes.iter().enumerate() {
                    let filaments = brush.is_none_or(|b| matches!(b.channel, Some(PaintChannel::Colour)));
                    // `toggle_model_objects_visibility`
                    if !vol.is_model_part() && brush.is_some_and(|b| filaments || b.channel.is_none()) {
                        continue;
                    }
                    let selected = scene.selected.contains(&i)
                        && (scene.focus().is_none() || scene.picks(vol.id) || scene.picks(inst.id));
                    let usual = if vol.is_model_part() {
                        let [r, g, b, a] = colors.of(vol.extruder_id(&o.config));
                        [r, g, b, if is_prism(o) { a.min(0.66) } else { a }]
                    } else {
                        match vol.kind {
                            orca_model::ModelVolumeType::NegativeVolume => [0.3, 0.3, 0.3, 0.4],
                            orca_model::ModelVolumeType::SupportBlocker => [1., 0.3, 0.3, 0.4],
                            orca_model::ModelVolumeType::SupportEnforcer => [0.3, 0.3, 1., 0.4],
                            _ => [1., 1., 0., 0.6],
                        }
                    };
                    let usual = match (options.halves, vol.is_model_part(), scene.selected.contains(&i)) {
                        (false, ..) => usual,
                        (_, false, _) => [0.75, 0.75, 0.75, 0.5],
                        (_, _, true) => [0., 1., 1., 1.],
                        _ => [1., 0., 1., 1.],
                    };
                    let printable = o.printable && inst.printable;
                    // Supports, seam and fuzzy skin are painted on a grey object (`force_neutral_color`).
                    let neutral = vol.is_model_part()
                        && brush.and_then(|b| b.channel).is_some_and(|c| !matches!(c, PaintChannel::Colour))
                        && scene.selected.contains(&i);
                    let usual = if neutral { [0.8, 0.8, 0.8, 1.] } else { usual };
                    // The colour tool leaves the colours of the ghost as they are without it.
                    let ghost = if filaments && selected {
                        brighten(Vec3::from_slice(&usual))
                    } else {
                        Vec3::from_slice(&usual)
                    };
                    let selected = selected && brush.is_none() && !options.halves && !options.native;
                    let shown = |[r, g, b, a]: [f32; 4]| {
                        let (rgb, a) = if printable { (Vec3::new(r, g, b), a) } else { (Vec3::ZERO, 0.5) };
                        (if selected { brighten(rgb) } else { rgb }, a)
                    };
                    let rows = inst.transform.compose(vol.transform).matrix;
                    let place = Mat4::from_cols_array_2d(
                        &[rows[0], rows[1], rows[2], [0., 0., 0., 1.]].map(|r| r.map(|v| v as f32)),
                    );
                    let place = place.transpose();
                    let turn = Mat3::from_mat4(place).inverse().transpose();
                    let mut push = |shape, color: Vec3, mode: f32| {
                        let turn = [turn.x_axis, turn.y_axis, turn.z_axis].map(|c| c.extend(0.));
                        let list = if mode > 0. { &mut clear } else { &mut solid };
                        list.push((shape, Part { place, turn, color: color.extend(mode) }));
                    };
                    let mode = |alpha: f32| {
                        // Below the plate goes away: `clip` in the shader
                        let clip = options.only.is_some();
                        match alpha < 1. {
                            true if clip => 8. + alpha,
                            true => 4. + alpha,
                            false => {
                                let wireframe = options.wireframe
                                    || options.preview_wireframe == Some(volume) && scene.selected.contains(&i);
                                -f32::from(wireframe) - 2. * f32::from(clip)
                            }
                        }
                    };
                    let brush = brush.filter(|_| scene.selected.contains(&i));
                    let paint = match brush {
                        Some(b) => crate::painting::facets(vol, b.channel, b.slot),
                        None => &vol.mmu_segmentation_facets,
                    };
                    if brush.is_some() && vol.is_model_part() {
                        // `_render_below_plate_volumes`
                        push(shared.shape(device, &vol.mesh, None, Default::default), ghost, 6.5);
                    }
                    let mut draw = |shape, (color, alpha)| push(shape, color, mode(alpha));
                    if paint.is_empty() || !printable {
                        draw(shared.shape(device, &vol.mesh, None, Default::default), shown(usual));
                        continue;
                    }
                    let selector = std::cell::LazyCell::new(|| TriangleSelector::new(&vol.mesh, paint));
                    for state in 0..=MAX_SLOTS {
                        if state == 0 || paint.uses_state(state) {
                            let tint = match state {
                                0 => usual,
                                n if filaments => colors.of(n.into()),
                                1 => [0.05, 0.27, 0.93, 1.],
                                2 => [0.94, 0.16, 0.06, 1.],
                                n => [n as f32 / 32., 0.4, 0.74, 1.],
                            };
                            draw(
                                shared.shape(device, &vol.mesh, Some((paint, state)), || selector.get_facets(state)),
                                shown(tint),
                            );
                        }
                    }
                }
            }
        }
        solid.append(&mut clear);
        let turn = shared.turn;
        shared.shapes.retain(|s| s.used + 4 > turn);
        let mut ghosts = vec![];
        if !bed_only && options.only.is_none() {
            imex_and_towers(scene, &mut data, &mut ghosts);
            crate::clearance::draw(scene, &mut data);
        }
        if let (Some(brush), Some((object, index))) = (brush, options.only) {
            let o = &scene.model.objects[object];
            for p in brush.section.map(|s| s.caps(o, index)).unwrap_or_default() {
                data.push([p.x, p.y, p.z, 0.25, 0.25, 0.25, 2., 0., 0.]);
            }
            for p in crate::section::sunk_outline(o, index) {
                data.push([p.x, p.y, p.z, 0.8, 0.3, 0., 1.4, 0., 0.]);
            }
        }
        let (parts, places): (Vec<_>, Vec<_>) = solid.into_iter().unzip();
        let places = (!places.is_empty()).then(|| {
            let mut bytes = Vec::with_capacity(places.len() * STEP as usize);
            for p in &places {
                let numbers =
                    [&p.place.to_cols_array()[..], &p.turn.map(|c| c.to_array()).concat(), &p.color.to_array()];
                bytes.extend_from_slice(bytemuck::cast_slice(&numbers.concat()));
                bytes.resize(bytes.len().next_multiple_of(STEP as usize), 0);
            }
            let buffer = device.create_buffer_init(&util::BufferInitDescriptor {
                label: None,
                contents: &bytes,
                usage: BufferUsages::UNIFORM,
            });
            let binding = BufferBinding { buffer: &buffer, offset: 0, size: BufferSize::new(128) };
            device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout: &shared.layouts[1],
                entries: &[BindGroupEntry { binding: 0, resource: BindingResource::Buffer(binding) }],
            })
        });
        let flat = device.create_buffer_init(&vertices(bytemuck::cast_slice(&data)));
        let counts = [plates, data.len() as u32];
        let pipelines = [shared.flat.clone(), shared.parts.clone(), shared.lines.clone()];
        Self {
            revision,
            plate: scene.current,
            only: options.only,
            alone: options.alone,
            ghosts,
            geometry: Geometry { flat, counts, parts, places, projection, group, pipelines },
        }
    }
    pub fn paint(
        self: &std::sync::Arc<Self>,
        rs: &egui_wgpu::RenderState,
        p: &egui::Painter,
        rect: egui::Rect,
        m: Mat4,
        extra: Extra<'_>,
    ) {
        let Extra { section, shown, lines, faces, split } = extra;
        // The rows of the projection are the axes of the view, with the scale of the window.
        let axis = |i: usize| m.row(i).truncate().normalize_or_zero();
        let (x, y) = (axis(0), axis(1));
        let dark = f32::from(p.ctx().style().visuals.dark_mode);
        let light =
            [x.extend(dark), y.extend(f32::from(shown.grid)), x.cross(y).extend(shown.overhangs.unwrap_or(-2.))]
                .map(|v| v.to_array());
        rs.queue.write_buffer(&self.geometry.projection, 80, bytemuck::cast_slice(&light));
        rs.queue.write_buffer(&self.geometry.projection, 128, bytemuck::cast_slice(&split));
        rs.queue.write_buffer(
            &self.geometry.projection,
            64,
            bytemuck::bytes_of(&section.map_or([0., 0., 0., f32::MAX], |s| s.normal.extend(s.distance).to_array())),
        );
        rs.queue.write_buffer(&self.geometry.projection, 0, bytemuck::cast_slice(&m.to_cols_array()));
        let size = glam::Vec2::new(rect.width(), rect.height());
        let corners: Vec<[f32; 7]> = lines
            .iter()
            .flat_map(|(color, lines)| {
                let corners = lines.iter().filter_map(|line| ribbon(m, size, line)).flatten();
                corners.map(|[x, y, z, w]| [x, y, z, w, color.x, color.y, color.z])
            })
            .collect();
        let lines = (!corners.is_empty()).then(|| {
            let contents = bytemuck::cast_slice(&corners);
            let buffer = util::BufferInitDescriptor { label: None, contents, usage: BufferUsages::VERTEX };
            (rs.device.create_buffer_init(&buffer), corners.len() as u32)
        });
        let faces = (!faces.is_empty())
            .then(|| (rs.device.create_buffer_init(&vertices(bytemuck::cast_slice(faces))), faces.len() as u32));
        p.add(egui_wgpu::Callback::new_paint_callback(rect, Draw(self.clone(), lines, faces)));
    }
}
pub(crate) type Corner = [f32; 9];
/// A triangle of a body with its colour and opacity.
pub(crate) type DesignFace = ([Vec3; 3], Vec3, f32);

/// The shading of a triangle, and its opacity for the fragment shader.
fn face([a, b, c]: [Vec3; 3], color: Vec3, alpha: f32) -> [Corner; 3] {
    let normal = (b - a).cross(c - a).normalize_or_zero();
    let rgb = color * (0.46 + 0.54 * normal.dot(Vec3::new(-0.35, -0.45, 0.82)).max(0.));
    [a, b, c].map(|p| [p.x, p.y, p.z, rgb.x, rgb.y, rgb.z, 4. + alpha, 1., 0.])
}

/// The colors of the filaments, as parts show them.
pub struct Filaments(Vec<[f32; 4]>);
impl Filaments {
    pub fn new(scene: &Scene) -> Self {
        let names = scene.config.strings("filament_colour").unwrap_or_default();
        Self(names.iter().map(|c| orca_config::flush::parse_color4(c).map(|v| f32::from(v) / 255.)).collect())
    }
    /// The color of a slot, from 1.
    pub fn plain(&self, slot: i32) -> [f32; 4] {
        let index = usize::try_from(slot - 1).ok().filter(|i| *i < self.0.len()).unwrap_or(0);
        self.0.get(index).copied().unwrap_or([0.8, 0.8, 0.8, 1.])
    }
    /// The same with black lifted so that its shading shows.
    pub fn of(&self, slot: i32) -> [f32; 4] {
        let [r, g, b, a] = self.plain(slot);
        let a = a.max(0.1);
        if r < 0.2 && g < 0.2 && b < 0.2 {
            let grey = 0.2 + 0.3 * (1. - a);
            return [grey, grey, grey, a];
        }
        [r, g, b, a]
    }
}

/// `GLVolume::brighten_color`: more lightness at the same hue and saturation.
fn brighten(color: Vec3) -> Vec3 {
    let light = (color.max_element() + color.min_element()) / 2.;
    let next = (light + 0.25).min(1.);
    let room = |l: f32| 1. - (2. * l - 1.).abs();
    if room(light) <= 0. { Vec3::splat(next) } else { Vec3::splat(next) + (color - light) * (room(next) / room(light)) }
}

/// The zones and copies of the heads of an IDEX or IQEX printer, and the prime towers. All show what is behind them.
fn imex_and_towers(scene: &Scene, data: &mut Vec<Corner>, bounds: &mut Vec<(i32, orca_geometry::BoundingBoxf3)>) {
    let c = &scene.config;
    let colors = Filaments::new(scene);
    let color = |slot: usize| Vec3::from_slice(&colors.of(slot as i32 + 1));
    for plate in &scene.plates.plates {
        let zones = plate.imex_zones(c);
        let [copy, mirror, danger, margin] = match orca_config::imex::cfg_enum::<ImexVizTheme>(c, "imex_viz_theme") {
            ImexVizTheme::Standard => {
                [[0.337, 0.706, 0.914, 0.22], [0.902, 0.624, 0., 0.22], [0.85, 0.1, 0.1, 0.4], [0.3, 0.9, 0.2, 0.2]]
            }
            ImexVizTheme::Deuteranopia => {
                [[0., 0.447, 0.698, 0.5], [0.941, 0.894, 0.259, 0.5], [0.2, 0.1, 0.8, 0.65], [0.8, 0.475, 0.655, 0.45]]
            }
            ImexVizTheme::Tritanopia => {
                [[0.835, 0.369, 0., 0.5], [0.8, 0.475, 0.655, 0.5], [0.85, 0.1, 0.1, 0.55], [0., 0.7, 0.6, 0.45]]
            }
            ImexVizTheme::HighContrast => {
                [[0., 0.6, 1., 0.65], [1., 0.6, 0., 0.65], [1., 0., 0., 0.75], [0., 1., 0.2, 0.6]]
            }
        };
        let strips = zones.collision_zones.iter().map(|b| [[b.min[0], b.min[1]], [b.max[0], b.max[1]]]);
        let zone = |b: &orca_config::imex::ZoneBox| [b.min, b.max];
        let fills = (zones.copy_zones.iter().map(|b| (zone(b), copy, -0.03)))
            .chain(zones.mirror_zones.iter().map(|b| (zone(b), mirror, -0.03)))
            .chain(strips.map(|b| (b, danger, -0.02)))
            .chain(zones.margin_bands.iter().map(|b| (zone(b), margin, -0.01)));
        let bed = &plate.volume.polygon;
        let s = plate.scale;
        for ([low, high], [r, g, b, alpha], z) in fills {
            let at = |x: f64, y: f64| Point::new_scale(s, x + plate.origin[0], y + plate.origin[1]);
            let cell = [at(low[0], low[1]), at(high[0], low[1]), at(high[0], high[1]), at(low[0], high[1])];
            let cell = Polygon::new(cell.to_vec());
            let cut = intersection_ex_by_piece(
                &[ExPolygon { contour: cell, holes: vec![] }],
                std::slice::from_ref(bed),
                Safety::None,
                s,
            );
            for [x, y] in orca_geometry::triangulate_expolygons_2f(&cut, false, s) {
                data.push([x, y, z, r, g, b, 4. + alpha, 0., 0.]);
            }
        }
    }
    // Only the current plate shows what its other heads print.
    let plate = &scene.plates.plates[scene.current];
    let ghosts = plate.imex_ghosts(c);
    let map = orca_config::variants::effective_physical_extruder_map(
        c.ints("physical_extruder_map"),
        c.floats("nozzle_diameter").map_or(0, |v| v.len() as i32),
    );
    let own = orca_config::imex::filaments(plate.config.string("imex_head_filament_map").unwrap_or_default());
    for (head, place) in ghosts {
        let slot = orca_config::imex::resolve_filament_for_head(&own, &map, head);
        let tint = slot.filter(|s| *s < colors.0.len()).map_or(Vec3::ZERO, color);
        for (i, k) in plate.instances() {
            let o = &scene.model.objects[i];
            for vol in o.volumes.iter().filter(|v| v.is_model_part()) {
                let t = place.compose(o.instances[k].transform).compose(vol.transform);
                let (lo, hi) = vol.mesh.bounds();
                let bbox = orca_geometry::BoundingBoxf3::new(lo.map(f64::from), hi.map(f64::from));
                bounds.push((head, bbox.transformed(t)));
                let [x, y, z] = [0, 1, 2].map(|k| Vec3::from(std::array::from_fn(|i| t.matrix[i][k] as f32)));
                let det = x.cross(y).dot(z);
                for f in vol.mesh.indices() {
                    let mut f = f.map(|v| Vec3::from(t.transform_point_f32(vol.mesh.vertices()[v])));
                    if det < 0. {
                        f.swap(1, 2);
                    }
                    data.extend(face(f, tint, 0.55));
                }
            }
        }
    }
    for (i, tower) in scene.towers.iter().enumerate() {
        for (f, filament) in tower.iter().flat_map(|t| t.triangles(scene.tower_place(i))) {
            data.extend(face(f, color((filament.max(1) - 1) as usize), 0.66));
        }
    }
}

/// A line of 1.5 pixels as two triangles in the space of the screen, a hair before the edge that it lies on.
fn ribbon(m: Mat4, size: glam::Vec2, line: &[Vec3; 2]) -> Option<[[f32; 4]; 6]> {
    let [a, b] = line.map(|p| m * p.extend(1.));
    if a.w <= 0. || b.w <= 0. {
        return None;
    }
    let along = ((b.truncate().truncate() / b.w - a.truncate().truncate() / a.w) * size).normalize_or_zero();
    let side = along.perp() * 1.5 / size;
    let corner = |p: Vec4, side: glam::Vec2| [p.x + side.x * p.w, p.y + side.y * p.w, p.z - 1e-5 * p.w, p.w];
    let [c, d, e, f] = [corner(a, side), corner(a, -side), corner(b, side), corner(b, -side)];
    Some([c, d, e, e, d, f])
}
#[test]
fn ribbons_are_one_and_a_half_pixels_wide() {
    let [a, b, ..] = ribbon(Mat4::IDENTITY, glam::Vec2::new(300., 100.), &[Vec3::ZERO, Vec3::X]).unwrap();
    assert!((a[0], b[0]) == (0., 0.) && ((a[1] - b[1]) * 50. - 1.5).abs() < 1e-6, "{a:?} {b:?}");
    assert!(ribbon(Mat4::from_scale(-Vec3::ONE), glam::Vec2::ONE, &[Vec3::ZERO, Vec3::X]).is_some());
}

/// The scene, and the lines over it with the number of their corners.
struct Draw(std::sync::Arc<View>, Option<(Buffer, u32)>, Option<(Buffer, u32)>);
impl CallbackTrait for Draw {
    fn paint(&self, _: egui::PaintCallbackInfo, pass: &mut RenderPass<'static>, _: &CallbackResources) {
        let g = &self.0.geometry;
        let flat = |pass: &mut RenderPass<'static>, from, to| {
            if from < to {
                pass.set_pipeline(&g.pipelines[0]);
                pass.set_vertex_buffer(0, g.flat.slice(..));
                pass.draw(from..to, 0..1);
            }
        };
        pass.set_bind_group(0, &g.group, &[]);
        flat(pass, 0, g.counts[0]);
        if let Some(places) = &g.places {
            pass.set_pipeline(&g.pipelines[1]);
            for (i, part) in g.parts.iter().enumerate() {
                pass.set_bind_group(1, places, &[(i as u64 * STEP) as u32]);
                for (buffer, count) in part.iter() {
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..*count, 0..1);
                }
            }
        }
        if let Some((buffer, count)) = &self.1 {
            pass.set_pipeline(&g.pipelines[2]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*count, 0..1);
        }
        flat(pass, g.counts[0], g.counts[1]);
        if let Some((buffer, count)) = &self.2 {
            pass.set_pipeline(&g.pipelines[0]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..*count, 0..1);
        }
    }
}

/// `smooth_cylinder(16, …)` with a height of 0.2. The original gives `gouraud_light` no normals for it,
/// which leaves the ambient light of 0.3 and the emission of 0.5. Faces that look away are left out.
pub(crate) fn disc(m: Mat4, foot: Vec3, radius: f32, [r, g, b, alpha]: [f32; 4]) -> Vec<Corner> {
    let up = Vec3::Z * 0.2;
    let rim = |i: usize| {
        let (sin, cos) = (i as f32 * std::f32::consts::TAU / 16.).sin_cos();
        foot + Vec3::new(cos, sin, 0.) * radius
    };
    let sides = (0..16).flat_map(|i| {
        let (a, b) = (rim(i), rim(i + 1));
        [[a, b, b + up], [a, b + up, a + up], [foot, b, a], [foot + up, a + up, b + up]]
    });
    let faces = |t: &[Vec3; 3]| {
        let [a, b, c] = t.map(|p| m.project_point3(p).truncate());
        (b - a).perp_dot(c - a) > 0.
    };
    sides.filter(faces).flatten().map(|p| [p.x, p.y, p.z, r * 0.8, g * 0.8, b * 0.8, 4. + alpha, 0., 0.]).collect()
}

#[cfg(test)]
pub fn pick(scene: &Scene, m: Mat4, point: glam::Vec2) -> Option<usize> {
    crate::painting::hit(scene, m, point).map(|h| h.object)
}

#[test]
fn bed_triangles_leave_the_notch_empty() {
    use orca_plates::{PartPlate, Shapes};
    let shape = Shapes {
        bed: vec![[0., 0.], [100., 0.], [100., 100.], [75., 100.], [75., 25.], [25., 25.], [25., 100.], [0., 100.]],
        ..Shapes::default()
    };
    let plate = PartPlate::new(0, [0.; 3], [100., 100., 200.], &shape);
    let mut data = vec![];
    plate_vertices(&mut data, &plate, &shape, None, true, true);
    let area: f32 = data
        .chunks_exact(3)
        .map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]];
            ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() * 0.5
        })
        .sum();
    assert_eq!(area, 6250.);
}
