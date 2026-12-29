//! TextureImportDialog. Keep the source mesh intact until Confirm.
use orca_mesh::IndexedTriangleSet;
use orca_model::Model;
use orca_project::color::{self, Rgb};
use std::io;

pub struct Source {
    pub object: usize,
    pub samples: Vec<Rgb>,
    pub vertex: bool,
}
pub struct Assignment {
    object: usize,
    mesh: Option<IndexedTriangleSet>,
    labels: Vec<usize>,
}
impl Assignment {
    pub fn apply(self, model: &mut Model, map: &[u8; 33]) -> io::Result<()> {
        let obj = &mut model.objects[self.object];
        if let Some(mesh) = self.mesh {
            obj.volumes[0].mesh = mesh.into();
            obj.volumes[0].loaded_stats = None;
        }
        let ids: Vec<_> = self.labels.into_iter().map(|i| map[i + 1] as usize).collect();
        color::assign(obj, &ids)
    }
}
pub fn convert(sources: &[Source], model: &Model, count: usize) -> Option<(Vec<Rgb>, Vec<Assignment>)> {
    let mut palette = vec![];
    let mut result = vec![];
    for src in sources {
        let [v] = model.objects.get(src.object)?.volumes.as_slice() else { return None };
        let (mesh, centers, mut labels) = if src.vertex && v.mesh.indices().len() < 10000 {
            let (p, ids) = color::cluster(&src.samples, count)?;
            let (m, labels) = orca_project::color_split::split(&v.mesh, &ids)?;
            (Some(m), p, labels)
        } else {
            let averaged;
            let samples = if src.vertex {
                if src.samples.len() != v.mesh.vertices().len() {
                    return None;
                }
                averaged = v
                    .mesh
                    .indices()
                    .iter()
                    .map(|f| {
                        [0, 1, 2].map(|k| f.iter().map(|&i| src.samples[i][k] as u16).sum::<u16>().div_euclid(3) as u8)
                    })
                    .collect::<Vec<_>>();
                &averaged
            } else {
                &src.samples
            };
            if samples.len() != v.mesh.indices().len() {
                return None;
            }
            let (p, ids) = color::face_clusters(samples, count)?;
            (None, p, ids)
        };
        let mut slots = Vec::new();
        for c in centers {
            let i = if let Some(i) = palette.iter().position(|&a| a == c) {
                i
            } else if palette.len() < 32 {
                palette.push(c);
                palette.len() - 1
            } else {
                (0..32)
                    .min_by(|&a, &b| color::difference(palette[a], c).total_cmp(&color::difference(palette[b], c)))?
            };
            slots.push(i);
        }
        for id in &mut labels {
            *id = slots[*id];
        }
        result.push(Assignment { object: src.object, mesh, labels });
    }
    Some((palette, result))
}

pub fn matching(colors: &[Rgb], filaments: &[String]) -> Vec<usize> {
    let palette: Vec<_> = filaments
        .iter()
        .take(32)
        .map(|s| {
            let [r, g, b, _] = orca_config::flush::parse_color4(s);
            [r, g, b]
        })
        .collect();
    colors
        .iter()
        .map(|&c| {
            palette
                .iter()
                .enumerate()
                .map(|(i, &p)| (i + 1, color::difference(c, p)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(0, |p| p.0)
        })
        .collect()
}
