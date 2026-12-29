//! 3DScene.cpp and 3DBed.cpp. A depth-tested egui_wgpu callback.
use crate::belt_tower::is_prism;
use crate::scene::Scene;
use eframe::{
    egui,
    egui_wgpu::{self, CallbackResources, CallbackTrait},
};
use glam::{Mat4, Vec3};
use orca_config::enums::ImexVizTheme;
use orca_edit::PaintChannel;
use orca_geometry::{ExPolygon, Point, Polygon, Safety, intersection_ex_by_piece};
use wgpu::{util::DeviceExt, *};

/// The most filaments that paint can name.
const MAX_SLOTS: u8 = 32;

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
        // What shows other parts behind it comes last.
        let mut clear = vec![];
        let colors = Filaments::new(scene);
        for (i, o) in scene.model.objects.iter().enumerate().filter(|_| !bed_only) {
            for inst in &o.instances {
                for vol in &o.volumes {
                    let focus = scene.focus();
                    let selected = scene.selected.contains(&i)
                        && (focus.is_none() || focus == Some(vol.id) || focus == Some(inst.id));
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
                    let transform = inst.transform.compose(vol.transform);
                    let mut draw = |mesh: &orca_mesh::IndexedTriangleSet, (color, alpha): (Vec3, f32)| {
                        let out = if alpha < 1. { &mut clear } else { &mut data };
                        for f in mesh.indices() {
                            let f = f.map(|v| Vec3::from(transform.transform_point_f32(mesh.vertices()[v])));
                            let mut f = face(f, color, alpha);
                            if alpha >= 1. {
                                for (p, uv) in f.iter_mut().zip([[0., 0.], [1., 0.], [0., 1.]]) {
                                    p[6] = if wireframe { -1. } else { 0. };
                                    p[7..].copy_from_slice(&uv);
                                }
                            }
                            out.extend(f);
                        }
                    };
                    let brush = brush.filter(|_| scene.selected.contains(&i));
                    let paint = match brush {
                        Some(b) => crate::painting::facets(vol, b.channel, b.slot),
                        None => &vol.mmu_segmentation_facets,
                    };
                    let filaments = brush.is_none_or(|b| matches!(b.channel, Some(PaintChannel::Colour)));
                    if paint.is_empty() || !printable {
                        draw(&vol.mesh, shown(usual));
                        continue;
                    }
                    let selector = orca_model::TriangleSelector::new(&vol.mesh, paint);
                    for state in 0..=MAX_SLOTS {
                        if state == 0 || paint.uses_state(state) {
                            let tint = match state {
                                0 => usual,
                                n if filaments => colors.of(n.into()),
                                1 => [0.05, 0.27, 0.93, 1.],
                                2 => [0.94, 0.16, 0.06, 1.],
                                n => [n as f32 / 32., 0.4, 0.74, 1.],
                            };
                            draw(&selector.get_facets(state), shown(tint));
                        }
                    }
                }
            }
        }
        data.append(&mut clear);
        if !bed_only && brush.is_none() {
            imex_and_towers(scene, &mut data);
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
fn imex_and_towers(scene: &Scene, data: &mut Vec<Corner>) {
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
