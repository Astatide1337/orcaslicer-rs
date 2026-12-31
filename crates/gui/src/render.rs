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

fn plate_vertices(
    data: &mut Vec<[f32; 9]>,
    plate: &orca_plates::PartPlate,
    bed: &[[f64; 2]],
    artwork: Option<&crate::bed::Artwork>,
) {
    if let Some(art) = artwork
        && let Some(mesh) = &art.mesh
    {
        // Bed3D::update_model_offset centers the model on the printable
        // bounds. The origin can be anywhere, including the middle of the bed.
        let [x, y, _] = plate.volume.bbox.center();
        let mut offset = Vec3::new(x as f32, y as f32, -0.45);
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
    for [x, y] in triangles {
        let u = (x - min[0]) * w.recip();
        let v = 1. - (y - min[1]) * h.recip();
        data.push([x, y, -0.04, 0.23, 0.26, 0.27, 1., u, v]);
    }
}

#[test]
fn artwork_follows_the_printable_bounds_on_offset_plates() {
    use orca_plates::{PartPlate, Shapes};
    let triangle = IndexedTriangleSet::new(vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]], vec![[0, 1, 2]]).unwrap();
    let mut art = crate::bed::Artwork { mesh: Some(orca_mesh::TriangleMesh::new(triangle)), texture: None, bbl: false };
    for (min, bbl, center) in
        [([-130., -130.], false, [350., -310.]), ([-10., 20.], false, [470., -160.]), ([0., 0.], true, [350., -310.])]
    {
        let [a, b] = min;
        let shape =
            Shapes { bed: vec![[a, b], [a + 260., b], [a + 260., b + 260.], [a, b + 260.]], ..Shapes::default() };
        let plate = PartPlate::new(1, [350., -310., 0.], [260., 260., 200.], &shape);
        art.bbl = bbl;
        let mut data = vec![];
        plate_vertices(&mut data, &plate, &shape.bed, Some(&art));
        assert_eq!(data[0][..2], center);
        assert_eq!(data[3][7..], [0., 1.]);
        assert_eq!(data[5][7..], [1., 0.]);
    }
}

/// The most filaments that paint can name.
const MAX_SLOTS: u8 = 32;

/// Triangles of one buffer. The smallest limit of a device is 256 MB.
const PIECE: usize = 1_000_000;
/// Uniform data of a part starts at multiples of this.
const STEP: u64 = 256;

/// What belongs to the device and outlives a view.
struct Shared {
    flat: RenderPipeline,
    parts: RenderPipeline,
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
            entry(0, ShaderStages::VERTEX_FRAGMENT, uniform(false, 80)),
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
                multisample: Default::default(),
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
            layouts: [view, part],
            sampler: device.create_sampler(&SamplerDescriptor {
                min_filter: FilterMode::Linear,
                mag_filter: FilterMode::Linear,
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
        let texture = rs.device.create_texture_with_data(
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
    pipelines: [RenderPipeline; 2],
}
pub struct View {
    pub revision: u64,
    geometry: Geometry,
    pub plate: usize,
    pub ghosts: Vec<(i32, orca_geometry::BoundingBoxf3)>,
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
        let resources = &mut rs.renderer.write().callback_resources;
        let shared = resources.entry::<Shared>().or_insert_with(|| Shared::new(rs));
        let projection = device.create_buffer(&BufferDescriptor {
            label: None,
            size: 80,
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
        let bed = &scene.plates.shapes.bed;
        for (i, plate) in scene.plates.plates.iter().enumerate() {
            if bed_only && i != scene.current {
                continue;
            }
            plate_vertices(&mut data, plate, bed, scene.artwork.as_deref());
        }
        let plates = data.len() as u32;
        // What shows other parts behind it comes last.
        let (mut solid, mut clear) = (vec![], vec![]);
        shared.turn += u64::from(!bed_only);
        let colors = Filaments::new(scene);
        for (i, o) in scene.model.objects.iter().enumerate().filter(|_| !bed_only) {
            for inst in &o.instances {
                for vol in &o.volumes {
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
                    let printable = o.printable && inst.printable;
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
                    let mut draw = |shape, (color, alpha): (Vec3, f32)| {
                        let mode = if alpha < 1. { 4. + alpha } else { -f32::from(wireframe) };
                        let turn = [turn.x_axis, turn.y_axis, turn.z_axis].map(|c| c.extend(0.));
                        let list = if alpha < 1. { &mut clear } else { &mut solid };
                        list.push((shape, Part { place, turn, color: color.extend(mode) }));
                    };
                    let brush = brush.filter(|_| scene.selected.contains(&i));
                    let paint = match brush {
                        Some(b) => crate::painting::facets(vol, b.channel, b.slot),
                        None => &vol.mmu_segmentation_facets,
                    };
                    let filaments = brush.is_none_or(|b| matches!(b.channel, Some(PaintChannel::Colour)));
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
        if !bed_only && brush.is_none() {
            imex_and_towers(scene, &mut data, &mut ghosts);
            crate::clearance::draw(scene, &mut data);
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
        let pipelines = [shared.flat.clone(), shared.parts.clone()];
        Self {
            revision,
            plate: scene.current,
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
type Corner = [f32; 9];

/// The shading of a triangle, and its opacity for the fragment shader.
fn face([a, b, c]: [Vec3; 3], color: Vec3, alpha: f32) -> [Corner; 3] {
    let normal = (b - a).cross(c - a).normalize_or_zero();
    let rgb = color * (0.46 + 0.54 * normal.dot(Vec3::new(-0.35, -0.45, 0.82)).max(0.));
    [a, b, c].map(|p| [p.x, p.y, p.z, rgb.x, rgb.y, rgb.z, 4. + alpha, 0., 0.])
}

/// The colors of the filaments, as parts show them.
struct Filaments(Vec<[f32; 4]>);
impl Filaments {
    fn new(scene: &Scene) -> Self {
        let names = scene.config.strings("filament_colour").unwrap_or_default();
        Self(names.iter().map(|c| orca_config::flush::parse_color4(c).map(|v| f32::from(v) / 255.)).collect())
    }
    /// The color of a slot, from 1. Black is lifted so that its shading shows.
    fn of(&self, slot: i32) -> [f32; 4] {
        let index = usize::try_from(slot - 1).ok().filter(|i| *i < self.0.len()).unwrap_or(0);
        let [r, g, b, a] = self.0.get(index).copied().unwrap_or([0.8, 0.8, 0.8, 1.]);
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

struct Draw(std::sync::Arc<View>);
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
        flat(pass, g.counts[0], g.counts[1]);
    }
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
    plate_vertices(&mut data, &plate, &shape.bed, None);
    let area: f32 = data
        .chunks_exact(3)
        .map(|t| {
            let [a, b, c] = [t[0], t[1], t[2]];
            ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() * 0.5
        })
        .sum();
    assert_eq!(area, 6250.);
}
