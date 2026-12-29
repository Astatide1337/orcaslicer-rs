//! GLCanvas3D::render_thumbnail_internal and shaders/140/thumbnail.{vs,fs}.
//! Orthographic projection, bottom-up rows and a software depth buffer.
use crate::{Picture, Project};
use glam::{Mat3, Vec2, Vec3};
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
        let offsets: &[_] = if view == View::Pick {
            &[[0.5, 0.5]]
        } else {
            &[[0.375, 0.125], [0.875, 0.375], [0.125, 0.625], [0.625, 0.875]]
        };
        let samples = offsets.len();
        let mut depth = vec![f32::NEG_INFINITY; width * height * samples];
        let mut colors = vec![[0u8; 4]; depth.len()];
        for part in &self.parts {
            let vertices = part.mesh.vertices();
            for face in part.mesh.indices() {
                let pts = face.map(|i| Vec3::from(vertices[i]));
                let [a, b, c] = pts.map(|v| rotation * (v - center));
                let normal = (b - a).cross(c - a);
                if normal.z <= 0. {
                    continue;
                }
                let rgba = part.shade(view, normal.normalize(), (a + b + c) / 3.);
                let [p, q, r] = [a, b, c].map(|v| v.truncate() * scale + size * 0.5);
                let lo = p.min(q).min(r).floor().max(Vec2::ZERO).as_uvec2();
                let hi = p.max(q).max(r).ceil().min(size).as_uvec2();
                let (u, v) = (q - p, r - p);
                let area = u.perp_dot(v);
                if area <= 0. {
                    continue;
                }
                for y in lo.y..hi.y {
                    for x in lo.x..hi.x {
                        for (sample, &[dx, dy]) in offsets.iter().enumerate() {
                            let d = Vec2::new(x as f32 + dx, y as f32 + dy) - p;
                            let s = d.perp_dot(v) / area;
                            let t = u.perp_dot(d) / area;
                            let w = 1. - s - t;
                            if s < 0. || t < 0. || w < 0. || w * pts[0].z + s * pts[1].z + t * pts[2].z < 0. {
                                continue;
                            }
                            let z = w * a.z + s * b.z + t * c.z;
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
                *out = ((group.iter().map(|p| p[channel] as usize).sum::<usize>() + samples / 2) / samples) as u8;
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
        let mut scene = Scene::default();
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
