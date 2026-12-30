//! TextureImportDialog. Keep the source mesh intact until Confirm.
use orca_mesh::IndexedTriangleSet;
use orca_model::Model;
use orca_project::color::{self, Rgb};
use std::{io, sync::Arc};

pub struct Source {
    pub textures: orca_project::TextureSet,
    pub object: usize,
    pub samples: Vec<Rgb>,
    pub vertex: bool,
    pub repair: bool,
}
pub struct Assignment {
    object: usize,
    pub(crate) mesh: Option<IndexedTriangleSet>,
    pub(crate) labels: Vec<usize>,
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
pub type Conversion = (Vec<Rgb>, Vec<Assignment>);

pub fn meshes(sources: &[Source], model: &Model) -> Option<Vec<Arc<IndexedTriangleSet>>> {
    sources
        .iter()
        .map(|src| {
            let [v] = model.objects.get(src.object)?.volumes.as_slice() else { return None };
            Some(v.mesh.clone())
        })
        .collect()
}

#[cfg(test)]
pub fn convert(sources: &[Source], model: &Model, count: usize, level: u8) -> Option<Conversion> {
    convert_with_progress(sources, &meshes(sources, model)?, count, level, |_| true)
}

pub fn convert_with_progress(
    sources: &[Source],
    meshes: &[Arc<IndexedTriangleSet>],
    count: usize,
    level: u8,
    progress: impl Fn(usize) -> bool,
) -> Option<Conversion> {
    if sources.len() != meshes.len() {
        return None;
    }
    let mut palette = vec![];
    let mut result = vec![];
    for (index, (src, input)) in sources.iter().zip(meshes).enumerate() {
        let check = |stage| progress((100 * index + stage) / sources.len());
        check(0).then_some(())?;
        let (mesh, centers, mut labels) = if src.vertex && input.indices().len() < 10000 {
            let (p, ids) = color::cluster_while(&src.samples, count, &|| check(10))?;
            check(50).then_some(())?;
            let (m, labels) = orca_project::color_split::split(input, &ids)?;
            (Some(m), p, labels)
        } else {
            let averaged;
            let samples = if src.vertex {
                if src.samples.len() != input.vertices().len() {
                    return None;
                }
                averaged = input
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
            if samples.len() != input.indices().len() {
                return None;
            }
            let refined;
            let (mesh, samples) = if src.textures.layers().is_empty() {
                (input.as_ref(), samples.as_slice())
            } else {
                check(5).then_some(())?;
                refined = src.textures.oversample(input, samples)?;
                (&refined.0, refined.1.as_slice())
            };
            // UV oversampling and sampling occupy the first 40 percent.
            let stage = |p| check(if src.textures.layers().is_empty() { p } else { 40 + p * 60 / 100 });
            stage(0).then_some(())?;
            // Failed optional repairs continue on the unmodified input.
            let repaired;
            let mapped;
            let (mesh, samples) = if src.repair
                && let Ok((out, _)) = orca_edit::repair_mesh(mesh, |_, _| stage(5))
            {
                repaired = out;
                mapped = resample(mesh, samples, &repaired)?;
                (&repaired, mapped.as_slice())
            } else {
                (mesh, samples)
            };

            let (m, p, ids) =
                if let Some(result) = color::smooth_clusters_with_progress(mesh, samples, count, level, &stage) {
                    result
                } else {
                    stage(65).then_some(())?;
                    let repaired = orca_edit::orient_texture_mesh(mesh)?;
                    let mapped = resample(mesh, samples, &repaired)?;
                    color::smooth_clusters_with_progress(&repaired, &mapped, count, level, &stage)?
                };
            (Some(m), p, ids)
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
        check(100).then_some(())?;
        result.push(Assignment { object: src.object, mesh, labels });
    }
    Some((palette, result))
}

fn resample(mesh: &IndexedTriangleSet, samples: &[Rgb], repaired: &IndexedTriangleSet) -> Option<Vec<Rgb>> {
    let tree = orca_geometry::AabbTreeTriangles::new_f32(mesh.vertices(), mesh.indices(), 0.)?;
    repaired
        .indices()
        .iter()
        .map(|f| {
            let [a, b, c] = f.map(|i| repaired.vertices()[i]);
            let center = [0, 1, 2].map(|k| f64::from((a[k] + b[k] + c[k]) / 3.));
            let (i, _, _) = tree.closest(center, f64::MAX)?;
            samples.get(i).copied()
        })
        .collect()
}

fn nearest(c: Rgb, palette: &[Rgb]) -> Option<(usize, f64)> {
    palette.iter().enumerate().map(|(i, &p)| (i + 1, color::difference(c, p))).min_by(|a, b| a.1.total_cmp(&b.1))
}

fn palette(filaments: &[String]) -> Vec<Rgb> {
    filaments
        .iter()
        .take(32)
        .map(|s| {
            let [r, g, b, _] = orca_config::flush::parse_color4(s);
            [r, g, b]
        })
        .collect()
}

// TexturePainting::match_clusters_to_filaments always finds the nearest installed
// filament, even for poor matches. The dialog applies its own threshold.
pub fn matching(colors: &[Rgb], filaments: &[String]) -> Vec<usize> {
    let existing = palette(filaments);
    colors.iter().map(|&c| nearest(c, &existing).map_or(0, |p| p.0)).collect()
}

// TextureImportDialog::do_auto_match compares only installed filaments.
// Zero requests a new filament, including when auto-merge is off.
pub fn apply_threshold(colors: &[Rgb], filaments: &[String], slots: &mut [usize]) {
    let existing = palette(filaments);
    for (&c, slot) in colors.iter().zip(slots) {
        if *slot > 0 && existing.get(*slot - 1).is_none_or(|&p| color::difference(c, p) > 5.) {
            *slot = 0;
        }
    }
}

#[derive(Default)]
pub struct Retained {
    added: Vec<String>,
    // Indices relative to the end of the installed palette. A cluster may
    // have used a different virtual color because the last match hit the cap.
    by_cluster: Vec<Option<usize>>,
}

impl Retained {
    pub fn update(&mut self, colors: &[Rgb], requests: &[usize], existing: &[String]) {
        let (resolved, added, _) = resolve(colors, requests, existing, self);
        self.remember(&resolved, added, existing.len());
    }

    pub fn remember(&mut self, resolved: &[usize], added: Vec<String>, original: usize) {
        self.added = added;
        self.by_cluster = resolved.iter().map(|i| i.checked_sub(original + 1)).collect();
    }
}

// Once full, use the closest entry including colors added earlier in this import.
pub fn resolve(
    colors: &[Rgb],
    slots: &[usize],
    filaments: &[String],
    retained: &Retained,
) -> (Vec<usize>, Vec<String>, bool) {
    let mut available = palette(filaments);
    let original = available.len();
    available.extend(palette(&retained.added).into_iter().take(32 - original));
    let mut dropped = false;
    let mut resolved: Vec<usize> = colors
        .iter()
        .zip(slots)
        .enumerate()
        .map(|(row, (&c, &slot))| {
            if slot != 0 {
                return slot;
            }
            if let Some(&Some(i)) = retained.by_cluster.get(row)
                && original + i < available.len()
            {
                return original + i + 1;
            }
            if let Some(i) = available[original..].iter().position(|&p| p == c) {
                return original + i + 1;
            }
            if available.len() == 32 {
                dropped = true;
                return nearest(c, &available).unwrap().0;
            }
            available.push(c);
            available.len()
        })
        .collect();
    // Compact unused virtual colors in creation order, then update the indices.
    let mut added = vec![];
    for (i, [r, g, b]) in available[original..].iter().enumerate() {
        let slot = original + i + 1;
        if resolved.contains(&slot) {
            added.push(format!("#{r:02X}{g:02X}{b:02X}"));
            for id in resolved.iter_mut().filter(|id| **id == slot) {
                *id = original + added.len();
            }
        }
    }
    (resolved, added, dropped)
}

#[test]
fn excess_colors_use_nearest_including_new_filaments() {
    let existing = vec!["#FF0000".to_owned(); 31];
    let (slots, added, dropped) =
        resolve(&[[0, 0, 255], [0, 0, 240], [248, 1, 0]], &[0; 3], &existing, &Retained::default());
    assert_eq!(slots, [32, 32, 1]);
    assert_eq!(added, ["#0000FF"]);
    assert!(dropped);
}

#[test]
fn new_filaments_for_poor_matches() {
    let existing = ["#FF0000".to_string(), "#0000FF".to_string()];
    let colors = [[254, 0, 0], [0, 250, 0], [0, 0, 255]];
    let mut slots = matching(&colors, &existing);
    assert_eq!(slots, [1, 1, 2]);
    apply_threshold(&colors, &existing, &mut slots);
    assert_eq!(slots, [1, 0, 2]);
}

#[test]
fn turning_off_merge_keeps_the_last_blue_slot() {
    let existing = vec!["#FF0000".to_owned(); 31];
    let colors = [[255, 0, 0], [0, 0, 255]];
    let mut added = Retained::default();
    added.update(&colors, &[1, 0], &existing);
    let (slots, kept, dropped) = resolve(&colors, &[0, 0], &existing, &added);
    assert!(dropped);
    assert_eq!(kept, ["#0000FF"]);
    assert_eq!(slots, [1, 32]);
}

#[test]
fn toggle_reuses_an_overflow_assignment_without_another_warning() {
    let existing = vec!["#FF0000".to_owned(); 31];
    let colors = [[0, 0, 255], [0, 0, 240]];
    let mut retained = Retained::default();
    assert!(resolve(&colors, &[0, 0], &existing, &retained).2);
    retained.update(&colors, &[0, 0], &existing);
    let (slots, added, dropped) = resolve(&colors, &[0, 0], &existing, &retained);
    assert_eq!(slots, [32, 32]);
    assert_eq!(added, ["#0000FF"]);
    assert!(!dropped);
}
