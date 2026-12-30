//! Model::obj_import_vertex_color_deal and obj_import_face_color_deal.
use super::{bad, quantize::Rng};
use orca_config::Value;
use orca_mesh::obj::ObjInfo;
use orca_model::ModelObject;
use std::io::Result;

#[derive(Default)]
pub struct ObjPalette {
    rng: Rng,
    pub colors: Vec<[u8; 3]>,
}

pub(crate) const CODES: [&str; 33] = [
    "", "4", "8", "0C", "1C", "2C", "3C", "4C", "5C", "6C", "7C", "8C", "9C", "AC", "BC", "CC", "DC", "EC", "0FC",
    "1FC", "2FC", "3FC", "4FC", "5FC", "6FC", "7FC", "8FC", "9FC", "AFC", "BFC", "CFC", "DFC", "EFC",
];

fn largest_angle([a, b, c]: [[f32; 3]; 3]) -> usize {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let dir = |a: [f32; 3], b: [f32; 3]| {
        let d = std::array::from_fn(|i| b[i] - a[i]);
        let norm = dot(d, d).sqrt();
        if norm > 0. { d.map(|x| x / norm) } else { d }
    };
    let ab = dir(a, b);
    let x = dot(ab, dir(a, c)).acos();
    let y = dot(ab.map(|v| -v), dir(b, c)).acos();
    let z = (std::f64::consts::PI - f64::from(x) - f64::from(y)) as f32;
    let angles = [x, y, z];
    (1..3).fold(0, |i, j| if angles[j] > angles[i] { j } else { i })
}

fn split(ids: [usize; 3], triangle: [[f32; 3]; 3]) -> String {
    let [a, b, c] = ids.map(|i| CODES[i]);
    if a == b && b == c {
        return a.into();
    }
    if b == c {
        return format!("{a}{b}{b}2");
    }
    if a == c {
        return format!("{b}{a}{a}6");
    }
    if a == b {
        return format!("{c}{a}{a}A");
    }
    match largest_angle(triangle) {
        0 => format!("{a}{b}{c}{b}{c}53"),
        1 => format!("{a}{b}{c}{a}{c}93"),
        _ => format!("{a}{b}{c}{b}{a}13"),
    }
}

// GuiColor.cpp uses DeltaE76 only after the shared assembly palette fills.
fn perceptual(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|x| {
        let v = f64::from(f32::from(x) / 255.);
        let linear = if v > 0.04045 { ((v + 0.055) / 1.055).powf(2.4) } else { v / 12.92 };
        (linear * 100.) as f32
    });
    let pivot = |v: f64| if v > 0.008856 { v.cbrt() } else { 7.787 * v + 16. / 116. };
    let x = pivot(f64::from(0.412453 * r + 0.357580 * g + 0.180423 * b) / 95.047);
    let y = pivot(f64::from(0.212671 * r + 0.715160 * g + 0.072169 * b) / 100.);
    let z = pivot(f64::from(0.019334 * r + 0.119193 * g + 0.950227 * b) / 108.883);
    [(116. * y - 16.) as f32, (500. * (x - y)) as f32, (200. * (y - z)) as f32]
}

impl ObjPalette {
    /// Returns whether OBJ colours override the assembly's filament IDs.
    pub fn paint(&mut self, object: &mut ModelObject, info: &ObjInfo) -> Result<bool> {
        let [v] = object.volumes.as_mut_slice() else { return Err(bad()) };
        let faces = v.mesh.indices();
        if !info.lost_material_name.is_empty() || !info.face_colors.is_empty() && info.face_colors.len() < faces.len() {
            return Err(bad());
        }
        let vertex = !info.vertex_colors.is_empty();
        let input = if vertex { &info.vertex_colors } else { &info.face_colors };
        if input.is_empty() || !vertex && !info.pngs.is_empty() {
            return Ok(false);
        }
        let (colors, labels) = self.rng.cluster(input);
        let mut mapping = Vec::new();
        for color in colors {
            if self.colors.len() < 32 {
                self.colors.push(color);
                mapping.push(self.colors.len());
            } else {
                let target = perceptual(color);
                let distance = |c| {
                    perceptual(c).into_iter().zip(target).map(|(a, b)| f64::from(a - b).powi(2)).sum::<f64>().sqrt()
                        as f32
                };
                let i = (0..32)
                    .min_by(|&i, &j| distance(self.colors[i]).total_cmp(&distance(self.colors[j])))
                    .ok_or_else(bad)?;
                mapping.push(i + 1);
            }
        }
        // OrcaSlicer.cpp clusters first. Model::obj_import_face_color_deal
        // can still reject a palette when mesh cleanup removed a face.
        if input.len() != if vertex { v.mesh.vertices().len() } else { faces.len() } {
            return Err(bad());
        }
        let ids: Vec<_> = labels.into_iter().map(|i| mapping[i]).collect();
        let first = *ids.first().ok_or_else(bad)? as i32;
        object.config.insert("extruder", Value::Int(first));
        v.config.insert("extruder", Value::Int(first));
        v.mmu_segmentation_facets = Default::default();
        for (i, face) in faces.iter().enumerate() {
            let text = if vertex {
                let tri = face.map(|j| ids[j]);
                // The asymmetric third test is intentional in Model.cpp.
                if tri[0] <= 1 && tri[1] <= 1 && tri[2] <= 2 {
                    continue;
                }
                split(tri, v.mesh.triangle(i))
            } else {
                CODES[ids[i]].into()
            };
            if !v.mmu_segmentation_facets.set_triangle_from_string(i, &text) {
                return Err(bad());
            }
        }
        Ok(true)
    }
}
