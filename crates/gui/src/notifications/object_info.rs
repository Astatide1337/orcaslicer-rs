//! The box about the selected object: Plater::show_object_info.
use crate::{
    manipulation::Picked,
    scene::{Editor, Scene},
};
use orca_config::cxx::format_g;
use orca_i18n::Language;
use orca_mesh::{IndexedTriangleSet, TriangleMesh, TriangleMeshStats};
use std::{collections::BTreeSet, sync::Arc};

const INCH: f64 = 0.0393700787;
#[derive(PartialEq)]
struct Key {
    revision: u64,
    picked: Option<Picked>,
    inches: bool,
    language: String,
}
#[derive(Default)]
pub struct Info {
    key: Option<Key>,
    /// The counts of parts that were not read from a file.
    known: Vec<(Arc<IndexedTriangleSet>, TriangleMeshStats)>,
}
pub struct Text {
    pub lines: String,
    pub errors: String,
    pub repair: bool,
}
impl Info {
    /// The new text if the selection or the scene has changed: nothing without a single object.
    pub fn update(&mut self, editor: &Editor, inches: bool, cat: &Language) -> Option<Option<Text>> {
        let key = Key { revision: editor.revision, picked: editor.scene.picked(), inches, language: cat.code.clone() };
        if self.key.as_ref() == Some(&key) {
            return None;
        }
        let text = key.picked.as_ref().and_then(|p| self.describe(&editor.scene, p, inches, cat));
        self.key = Some(key);
        Some(text)
    }
    fn stats(&mut self, volume: &orca_model::ModelVolume) -> TriangleMeshStats {
        if let Some(stats) = volume.loaded_stats {
            return stats;
        }
        if let Some((_, stats)) = self.known.iter().find(|(mesh, _)| Arc::ptr_eq(mesh, &volume.mesh)) {
            return *stats;
        }
        let stats = *TriangleMesh::new((*volume.mesh).clone()).stats();
        self.known.push((volume.mesh.clone(), stats));
        if self.known.len() > 32 {
            self.known.remove(0);
        }
        stats
    }
    fn describe(&mut self, scene: &Scene, picked: &Picked, inches: bool, cat: &Language) -> Option<Text> {
        let count = |id: &str, n: usize| {
            Some(Text { lines: cat.tr(id).replace("%1%", &n.to_string()), errors: String::new(), repair: false })
        };
        let (title, name, faces, size, volume, stats) = match picked {
            Picked::Copies(copies) => {
                let objects: BTreeSet<_> = copies.iter().map(|c| c.0).collect();
                let bodies: usize = copies.iter().map(|c| scene.model.objects[c.0].volumes.len()).sum();
                let &(index, copy) = copies.first()?;
                let o = &scene.model.objects[index];
                let whole = objects.len() == 1 && copies.len() == o.instances.len();
                if bodies > 1 && !whole {
                    return count("Number of currently selected objects: %1%\n", objects.len());
                }
                if o.volumes.is_empty() || o.instances.len() > 1 && whole || copies.len() != 1 {
                    return None;
                }
                let stats: Vec<_> = o.volumes.iter().map(|v| self.stats(v)).collect();
                let faces =
                    o.volumes.iter().filter(|v| v.is_model_part()).map(|v| v.mesh.indices().len()).sum::<usize>();
                let size = o.instance_convex_hull_bounding_box(&o.instances[copy], false).ok()?.size();
                ("Object name: %1%\n", &o.name, faces, size, o.stl_volume(), stats)
            }
            Picked::Parts { object, parts } => {
                let &[part] = parts.as_slice() else {
                    return count("Number of currently selected parts: %1%\n", parts.len());
                };
                let o = &scene.model.objects[*object];
                let v = &o.volumes[part];
                let t = o.instances.first()?.transform.compose(v.transform);
                let mut b = orca_geometry::BoundingBoxf3::default();
                for p in v.convex_hull().ok()?.vertices() {
                    b.merge(t.transform_point(p.map(f64::from)));
                }
                let stats = self.stats(v);
                let volume = f64::from(stats.volume) * orca_mesh::determinant(t).abs();
                ("Part name: %1%\n", &v.name, v.mesh.indices().len(), b.size(), volume, vec![stats])
            }
        };
        let scale = if inches { INCH } else { 1. };
        let mut lines = cat.tr(title).replace("%1%", name);
        let id = if inches { "Size: %1% x %2% x %3% in\n" } else { "Size: %1% x %2% x %3% mm\n" };
        let mut line = cat.tr(id).to_owned();
        for (i, v) in size.into_iter().enumerate() {
            line = line.replace(&format!("%{}%", i + 1), &format_g(v * scale, 6));
        }
        lines += &line;
        let id = if inches { "Volume: %1% in³\n" } else { "Volume: %1% mm³\n" };
        lines += &cat.tr(id).replace("%1%", &format_g(volume * scale.powi(3), 6));
        lines += &cat.tr("Triangles: %1%\n").replace("%1%", &faces.to_string());
        let open: usize = stats.iter().map(|s| s.open_edges).sum();
        let repaired: usize = stats
            .iter()
            .map(|s| {
                let r = s.repaired_errors;
                r.degenerate_facets + r.edges_fixed + r.facets_removed + r.facets_reversed + r.backwards_edges
            })
            .sum();
        let plural = |one: &str, many: &str, n: usize| cat.plural(one, many, n as u32).replace("%1$d", &n.to_string());
        let mut errors = vec![];
        if open > 0 {
            errors.push(plural("Error: %1$d non-manifold edge.", "Error: %1$d non-manifold edges.", open));
        }
        if repaired > 0 {
            errors.push(plural("%1$d error repaired", "%1$d errors repaired", repaired));
        }
        if open > 0 {
            errors.push(cat.tr("Tips:").into());
            errors.push(cat.tr("Use \"Fix Model\" to repair the mesh.").into());
        }
        Some(Text { lines, errors: errors.join("\n"), repair: open > 0 })
    }
}
