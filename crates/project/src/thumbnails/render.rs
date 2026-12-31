//! GLCanvas3D::render_thumbnail_internal and shaders/140/thumbnail.{vs,fs}.
//! Orthographic projection, bottom-up rows and a software depth buffer.
use crate::{Picture, Project};
use glam::{I64Vec2, Mat3, Vec2, Vec3};
use orca_config::DynamicConfig;
use orca_mesh::IndexedTriangleSet;
use orca_model::{ModelObject, TriangleSelector};
use std::f32::consts::FRAC_PI_4;

pub const PICTURES: [(&str, &str); 4] = [
    ("thumbnail_file", "plate"),
    ("thumbnail_no_light_file", "plate_no_light"),
    ("top_file", "top"),
    ("pick_file", "pick"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Plate,
    NoLight,
    Top,
    Pick,
}

/// Steps of a pixel to which the driver rounds the corners of a triangle.
const GRID: i64 = 256;

struct Part {
    mesh: IndexedTriangleSet,
    rgb: Vec3,
    alpha: u8,
    filament: u8,
    id: usize,
}

#[derive(Default)]
pub struct Scene {
    parts: Vec<Part>,
    /// The window's pick picture shows what is below the bed; the command line's does not.
    pub pick_below_bed: bool,
}

fn color(code: &str) -> (Vec3, u8) {
    let s = code.trim_start_matches('#');
    let channel = |i| s.get(i..i + 2).and_then(|v| u8::from_str_radix(v, 16).ok()).unwrap_or(255);
    let alpha = channel(6).max(26);
    let mut rgb = Vec3::new(channel(0) as f32, channel(2) as f32, channel(4) as f32) / 255.;
    if rgb.max_element() < 0.2 {
        rgb = Vec3::splat(0.2 + 0.3 * (1. - alpha as f32 / 255.));
    }
    (rgb, alpha)
}

impl Scene {
    pub fn add(&mut self, obj: &ModelObject, copy: usize, config: &DynamicConfig, loaded_ids: bool) {
        let Some(instance) = obj.instances.get(copy) else { return };
        if !obj.printable || !instance.printable {
            return;
        }
        let colors = config.strings("filament_colour").unwrap_or_default();
        let id = instance.loaded_id.filter(|id| loaded_ids && *id > 0).unwrap_or(instance.id.0);
        for vol in obj.volumes.iter().filter(|v| v.is_model_part()) {
            let default = vol.extruder_id(&obj.config).max(1) as usize;
            let mut add = |mut mesh: IndexedTriangleSet, tool: usize| {
                mesh.transform(vol.transform, true);
                mesh.transform(instance.transform, true);
                let filament = tool - 1;
                let (rgb, alpha) = color(colors.get(filament).or(colors.first()).map_or("", String::as_str));
                self.parts.push(Part { mesh, rgb, alpha, filament: filament as u8, id });
            };
            if vol.mmu_segmentation_facets.is_empty() {
                add((*vol.mesh).clone(), default);
            } else {
                let paint = TriangleSelector::new(&vol.mesh, &vol.mmu_segmentation_facets);
                for tool in (0..=32).filter(|&i| paint.has_facets(i)) {
                    add(paint.get_facets(tool), if tool == 0 { default } else { tool as usize });
                }
            }
        }
    }

    pub fn render(&self, width: usize, height: usize, view: View, bed: [[f64; 3]; 2]) -> Picture {
        let mut image = Picture { width, height, pixels: vec![0; width * height * 4] };
        if self.parts.is_empty() {
            return image;
        }
        let size = Vec2::new(width as f32, height as f32);
        let (rotation, center, extent) = if matches!(view, View::Top | View::Pick) {
            let [a, b] = bed.map(|p| Vec3::from(p.map(|x| x as f32)));
            (Mat3::IDENTITY, (a + b) * 0.5, (b - a).truncate())
        } else {
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = -lo;
            for part in &self.parts {
                let (a, b) = part.mesh.bounds();
                lo = lo.min(a.into());
                hi = hi.max(b.into());
            }
            lo.z = -(orca_geometry::EPSILON as f32);
            let rot = Mat3::from_rotation_x(-FRAC_PI_4) * Mat3::from_rotation_z(FRAC_PI_4);
            let span = (hi - lo) * Vec3::new(1.02, 1.02, 1.04);
            (rot, (lo + hi) * 0.5, (rot.abs() * span).truncate() * 1.025)
        };
        let scale = (size / extent).min_element();
        if !scale.is_finite() || scale <= 0. {
            return image;
        }
        // The source requests half the driver's sample limit, except for exact pick IDs.
        let offsets: &[_] =
            if view == View::Pick { &[[128, 128]] } else { &[[96, 32], [224, 96], [32, 160], [160, 224]] };
        let samples = offsets.len();
        let pick = view == View::Pick;
        let clip = !(pick && self.pick_below_bed);
        let mut depth = vec![f32::NEG_INFINITY; width * height * samples];
        let mut colors = vec![[0u8; 4]; depth.len()];
        for part in &self.parts {
            let vertices = part.mesh.vertices();
            for face in part.mesh.indices() {
                let pts = face.map(|i| Vec3::from(vertices[i]));
                let [a, b, c] = pts.map(|v| rotation * (v - center));
                let normal = (b - a).cross(c - a);
                if normal.z <= 0. && !pick {
                    continue;
                }
                let rgba = part.shade(view, normal.normalize(), (a + b + c) / 3.);
                // Corners lie on a grid of 1/256 of a pixel, so that a sample on a common edge belongs to one side.
                let mut face = [0, 1, 2].map(|i| {
                    let at = ([a, b, c][i].truncate() * scale + size * 0.5) * GRID as f32;
                    (
                        I64Vec2::new(at.x.round_ties_even() as i64, at.y.round_ties_even() as i64),
                        [a, b, c][i].z,
                        pts[i].z,
                    )
                });
                let area = (face[1].0 - face[0].0).perp_dot(face[2].0 - face[0].0);
                if area == 0 || area < 0 && !pick {
                    continue;
                }
                if area < 0 {
                    face.swap(1, 2);
                }
                let [p, q, r] = face.map(|v| v.0);
                let lo = p.min(q).min(r).div_euclid(I64Vec2::splat(GRID)).max(I64Vec2::ZERO);
                let hi = p.max(q).max(r).div_euclid(I64Vec2::splat(GRID)) + 1;
                let hi = hi.min(I64Vec2::new(width as i64, height as i64));
                let edges = [(q, r), (r, p), (p, q)].map(|(from, to)| (from, to - from));
                let weights = |at: I64Vec2| edges.map(|(from, along): (I64Vec2, I64Vec2)| along.perp_dot(at - from));
                let mix = |w: [i64; 3], v: [f32; 3]| {
                    (w[0] as f32 * v[0] + w[1] as f32 * v[1] + w[2] as f32 * v[2]) / area.abs() as f32
                };
                for y in lo.y..hi.y {
                    for x in lo.x..hi.x {
                        let corner = I64Vec2::new(x, y) * GRID;
                        // The shader drops what is below the bed. It runs once for each pixel, at the
                        // middle, which can lie outside the triangle for a pixel on an edge.
                        if clip && mix(weights(corner + GRID / 2), face.map(|v| v.2)) < 0. {
                            continue;
                        }
                        for (sample, &offset) in offsets.iter().enumerate() {
                            let w = weights(corner + I64Vec2::from(offset));
                            let covers = |i: usize| {
                                let along = edges[i].1;
                                w[i] > 0 || w[i] == 0 && (along.y < 0 || along.y == 0 && along.x < 0)
                            };
                            if !(0..3).all(covers) {
                                continue;
                            }
                            let z = mix(w, face.map(|v| v.1));
                            let i = (y as usize * width + x as usize) * samples + sample;
                            if z > depth[i] {
                                depth[i] = z;
                                colors[i] = rgba;
                            }
                        }
                    }
                }
            }
        }
        for (pixel, group) in image.pixels.chunks_exact_mut(4).zip(colors.chunks_exact(samples)) {
            for (channel, out) in pixel.iter_mut().enumerate() {
                // The arithmetic of the driver decides which way a half is rounded.
                let sample = |i: usize| group[i][channel] as f32 * (1. / 255.);
                let mean = match samples {
                    1 => sample(0),
                    _ => ((sample(0) + sample(1)) + (sample(2) + sample(3))) * 0.25,
                };
                *out = (mean * 255.).round_ties_even() as u8;
            }
        }
        image
    }
}

impl Part {
    fn shade(&self, view: View, n: Vec3, pos: Vec3) -> [u8; 4] {
        if view == View::Pick {
            let [r, g, b, _] = (self.id as u32).to_le_bytes();
            return [r, g, b, 255];
        }
        let (rgb, alpha) = if view == View::NoLight {
            (self.rgb, 255 - self.filament)
        } else {
            let top = Vec3::new(-0.4574957, 0.4574957, 0.7624929);
            let front = Vec3::new(0.6985074, 0.1397015, 0.6985074);
            let diffuse = 0.4 + 0.48 * n.dot(top).max(0.) + 0.18 * n.dot(front).max(0.);
            let eye = (Vec3::Z * 1000. - pos).normalize_or_zero();
            let spec = 0.075 * eye.dot((-top).reflect(n)).max(0.).powi(20);
            (self.rgb * diffuse + Vec3::splat(spec), self.alpha)
        };
        let [r, g, b] = (rgb * 255.).to_array().map(|x| x.round() as u8);
        [r, g, b, alpha]
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SaveMode {
    Project,
    Sliced,
    Cli,
}

impl Project {
    /// Desktop saves replace previous pictures. CLI export can reuse valid source parts.
    pub fn render_plate(&mut self, index: usize, bed: [[f64; 3]; 2], mode: SaveMode, skip_useless_pick: bool) {
        let plate = &mut self.plates[index];
        let mut scene = Scene { pick_below_bed: mode != SaveMode::Cli, ..Default::default() };
        for &(o, i) in &plate.objects_and_instances {
            if let Some(obj) = self.model.objects.get(o) {
                if plate.sliced.as_ref().is_some_and(|s| {
                    obj.instances.get(i).and_then(|i| i.loaded_id).is_some_and(|id| s.left_out.contains(&id))
                }) {
                    continue;
                }
                scene.add(obj, i, &self.config, mode != SaveMode::Project);
            }
        }
        let views = [View::Plate, View::NoLight, View::Top, View::Pick];
        for ((key, prefix), view) in PICTURES.into_iter().zip(views) {
            let path = format!("Metadata/{prefix}_{}.png", index + 1);
            if mode == SaveMode::Cli && self.parts.contains_key(&path) {
                continue;
            }
            if skip_useless_pick
                && matches!(view, View::Top | View::Pick)
                && !(2..=64).contains(&plate.objects_and_instances.len())
            {
                continue;
            }
            let pic = scene.render(512, 512, view, bed);
            if view == View::Plate {
                plate.small_thumbnail = Some(pic.small().to_png())
            }
            self.parts.insert(path.clone(), pic.to_png());
            plate.settings.insert(key.into(), path);
        }
    }
}
