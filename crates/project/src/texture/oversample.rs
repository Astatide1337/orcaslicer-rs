//! TextureToColor.cpp linear_subdivision and seven-point face sampling.
use super::{Texture, TextureSet};
use crate::color::Rgb;
use orca_mesh::IndexedTriangleSet;
use std::collections::HashMap;

type Uv = [[f32; 2]; 3];

impl Texture {
    fn quadrature(&self, uv: Uv) -> Rgb {
        // Hammer quadrature. Convert each bilinear sample to integer RGB
        // before accumulating the floating-point weighted channels.
        #[allow(clippy::excessive_precision)]
        const RULE: [([f32; 3], f32); 7] = [
            ([1. / 3.; 3], 0.225),
            ([0.059715871, 0.470142064, 0.470142064], 0.132394152),
            ([0.470142064, 0.059715871, 0.470142064], 0.132394152),
            ([0.470142064, 0.470142064, 0.059715871], 0.132394152),
            ([0.797426985, 0.101286507, 0.101286507], 0.125939181),
            ([0.101286507, 0.797426985, 0.101286507], 0.125939181),
            ([0.101286507, 0.101286507, 0.797426985], 0.125939181),
        ];
        let mut rgb = [0.; 3];
        for ([a, b, c], w) in RULE {
            let sample = self.bilinear([0, 1].map(|i| a * uv[0][i] + b * uv[1][i] + c * uv[2][i]));
            for i in 0..3 {
                rgb[i] += w * f32::from(sample[i]);
            }
        }
        rgb.map(|v| v as u8)
    }
}

fn children<T: Copy>([a, b, c]: [T; 3], [ab, bc, ca]: [T; 3]) -> [[T; 3]; 4] {
    [[a, ab, ca], [ab, b, bc], [ab, bc, ca], [ca, bc, c]]
}

impl TextureSet {
    pub fn oversample(&self, mesh: &IndexedTriangleSet, base: &[Rgb]) -> Option<(IndexedTriangleSet, Vec<Rgb>)> {
        if base.is_empty() || base.len() != mesh.indices().len() {
            return None;
        }
        let mut vertices = mesh.vertices().to_vec();
        let mut faces = mesh.indices().to_vec();
        let mut layers = vec![None; faces.len()];
        for layer in &self.layers {
            for &(i, uv) in &layer.faces {
                *layers.get_mut(i)? = Some((&layer.image, uv));
            }
        }
        let mut factor = 1;
        while faces.len() < 10_000 {
            // Share geometric midpoints, but interpolate UVs independently at seams.
            let mut edges = HashMap::new();
            let mut next = Vec::with_capacity(4 * faces.len());
            let mut maps = Vec::with_capacity(4 * faces.len());
            for (f, layer) in faces.into_iter().zip(layers) {
                let mids = [0, 1, 2].map(|k| {
                    let (a, b) = (f[k], f[(k + 1) % 3]);
                    *edges.entry((a.min(b), a.max(b))).or_insert_with(|| {
                        let id = vertices.len();
                        vertices.push([0, 1, 2].map(|i| (vertices[a][i] + vertices[b][i]) * 0.5));
                        id
                    })
                });
                next.extend(children(f, mids));
                if let Some((img, uv)) = layer {
                    let mid = [0, 1, 2].map(|k| [0, 1].map(|i| (uv[k][i] + uv[(k + 1) % 3][i]) * 0.5));
                    maps.extend(children(uv, mid).map(|t| Some((img, t))));
                } else {
                    maps.extend([None; 4]);
                }
            }
            factor *= 4;
            faces = next;
            layers = maps;
        }
        let colors = layers
            .into_iter()
            .enumerate()
            .map(|(i, layer)| layer.map_or_else(|| base[i / factor], |(img, uv)| img.quadrature(uv)))
            .collect();
        Some((IndexedTriangleSet::new(vertices, faces).ok()?, colors))
    }
}

#[test]
fn shared_diagonal_distinct_uvs() {
    let mesh = IndexedTriangleSet::new(
        vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        vec![[0, 1, 2], [0, 2, 3]],
    )
    .unwrap();
    // The C++ probe fills the OpenCV BGR buffer with byte i * 31 mod 256.
    let pixels = (0..12).flat_map(|i| [2, 1, 0].map(|k| ((3 * i + k) * 31) as u8)).collect();
    let image = Texture { width: 4, height: 3, channels: 3, orientation: 1, pixels: std::sync::Arc::new(pixels) };
    let mut set = TextureSet::default();
    set.record(&image, 0, [[0., 0.], [1., 0.], [1., 1.]]);
    set.record(&image, 1, [[-0.25, 1.], [0., 0.125], [1.5, 0.25]]);
    let (out, rgb) = set.oversample(&mesh, &[[0; 3]; 2]).unwrap();
    assert_eq!((out.vertices().len(), out.indices().len(), rgb.len()), (16641, 32768, 32768));
    assert_eq!(out.indices()[16384], [0, 4227, 10466]);
    assert_eq!(rgb[16384], [180, 149, 185]);
    // Pinned linear_subdivision + sample_face_color, in output order.
    let mut crc = crc32fast::Hasher::new();
    for x in out.vertices().iter().flatten() {
        crc.update(&x.to_le_bytes());
    }
    for (face, color) in out.indices().iter().zip(rgb) {
        for &i in face {
            crc.update(&(i as u32).to_le_bytes());
        }
        crc.update(&color);
    }
    assert_eq!(crc.finalize(), 0x955a627d);
}
