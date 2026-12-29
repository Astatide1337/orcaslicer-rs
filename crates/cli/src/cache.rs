//! Print.cpp's per-plate slice data.
mod hash;
mod load;
use crate::report::{EXPORT_CACHE_DIRECTORY_CREATE_FAILED, EXPORT_CACHE_WRITE_FAILED};
pub use load::load;
use orca_geometry::{BoundingBox, ExPolygon, Extents, Polygon, SurfaceCollection};
use orca_slicer::print::{Layer, LayerRegion, Print, PrintObject, SupportLayer};
use orca_toolpath::{ExtrusionEntity, ExtrusionEntityCollection, ExtrusionPath};
use serde_json::{Value, json};
use std::path::Path;

fn bbox(b: BoundingBox) -> [i64; 4] {
    [b.min.x, b.min.y, b.max.x, b.max.y]
}
fn points(p: &Polygon) -> Vec<i64> {
    p.points.iter().flat_map(|p| [p.x, p.y]).collect()
}
fn polygon(p: &ExPolygon) -> Value {
    json!({"contour":points(&p.contour),"holes":p.holes.iter().map(points).collect::<Vec<_>>()})
}
fn polygons(ps: &[ExPolygon]) -> Vec<Value> {
    ps.iter().map(polygon).collect()
}
fn surfaces(s: &SurfaceCollection) -> Vec<Value> {
    s.surfaces
        .iter()
        .map(|p| {
            json!({
                "expolygon": polygon(&p.expolygon),
                "surface_type": p.surface_type as u8,
                "thickness": p.thickness,
                "thickness_layers": p.thickness_layers,
                "bridge_angle": p.bridge_angle,
                "extra_perimeters": p.extra_perimeters,
            })
        })
        .collect()
}

fn path(p: &ExtrusionPath) -> Value {
    let points: Vec<_> = p.polyline.points.iter().map(|q| [q.x, q.y, q.z]).collect();
    json!({
        "polyline": points,
        "mm3_per_mm": p.mm3_per_mm,
        "height": f64::from(p.height),
        "width": f64::from(p.width),
        "role": p.role as u8,
        "no_extrusion": p.no_extrusion,
    })
}

fn entity(e: &ExtrusionEntity) -> Value {
    let paths = |ps: &[ExtrusionPath]| ps.iter().map(path).collect::<Vec<_>>();
    match e {
        ExtrusionEntity::Path(p) => json!({"entity_type": "path", "paths": [path(p)]}),
        ExtrusionEntity::Loop(l) => json!({"entity_type": "loop", "loop_role": l.loop_role, "paths": paths(&l.paths)}),
        ExtrusionEntity::MultiPath { paths: ps, .. } => json!({"entity_type": "multipath", "paths": paths(ps)}),
        ExtrusionEntity::Collection(c) => collection(c),
    }
}

fn collection(c: &ExtrusionEntityCollection) -> Value {
    json!({
        "entity_type": "collection",
        "no_sort": c.no_sort,
        "entities": c.entities.iter().map(entity).collect::<Vec<_>>(),
    })
}

fn region(r: &LayerRegion, hash: u64) -> Value {
    json!({
        "config_hash": hash,
        "fill_expolygons": polygons(&r.fill_expolygons),
        "fill_no_overlap_expolygons": polygons(&r.fill_no_overlap_expolygons),
        "fill_surfaces": surfaces(&r.fill_surfaces),
        "fills": collection(&r.fills),
        "perimeters": collection(&r.perimeters),
        "raw_slices": polygons(&r.raw_slices),
        "slices": surfaces(&r.slices),
        "thin_fills": collection(&r.thin_fills),
        "unsupported_bridge_edges": [],
    })
}

fn layer(l: &Layer, hashes: &[u64]) -> Value {
    let regions: Vec<_> = l.regions.iter().zip(hashes).map(|(r, &h)| region(r, h)).collect();
    json!({
        "layer_id": l.id,
        "slice_z": l.slice_z,
        "print_z": l.print_z,
        "height": l.height,
        "sliced_polygons": polygons(&l.lslices),
        "sliced_bboxes": l.lslices_bboxes.iter().copied().map(bbox).collect::<Vec<_>>(),
        "overhang_polygons": polygons(&l.overhangs_for_lift),
        "overhang_bbox": bbox(l.overhangs_for_lift.extents()),
        "layer_regions": regions,
    })
}

fn support(l: &SupportLayer) -> Value {
    json!({
        "layer_id": l.id,
        "height": l.height,
        "slice_z": -1.0,
        "print_z": l.print_z,
        "sliced_polygons": [],
        "sliced_bboxes": [],
        "layer_regions": [],
        "overhang_bbox": [0,0,0,0],
        "overhang_polygons": [],
        "support_islands": polygons(&l.islands),
        "support_fills": collection(&l.fills),
        "interface_id": l.interface_id,
        "support_type": 0,
    })
}

fn identify(o: &PrintObject) -> usize {
    let instance = &o.model.instances[o.instances[0].instance];
    instance.loaded_id.filter(|&i| i > 0).unwrap_or(instance.id.0)
}
fn object(o: &PrintObject) -> Value {
    let hashes: Vec<_> = o.regions.all.iter().map(|r| hash::region(&r.config)).collect();
    let groups: Vec<_> = o
        .first_layer_groups
        .iter()
        .map(|g| json!({"group_id": g.id, "volume_ids": g.volumes, "slices": polygons(&g.slices)}))
        .collect();
    json!({
        "identify_id": identify(o),
        "name": o.model.name,
        "layers": o.layers.iter().map(|l| layer(l, &hashes)).collect::<Vec<_>>(),
        "support_layers": o.support_layers.iter().map(support).collect::<Vec<_>>(),
        "first_layer_groups": groups,
    })
}

pub fn export(print: &Print, dir: &Path, pretty: bool) -> Result<(), i32> {
    if !dir.exists() {
        std::fs::create_dir(dir).map_err(|_| EXPORT_CACHE_DIRECTORY_CREATE_FAILED)?;
    }
    if !dir.is_dir() || dir.is_symlink() {
        return Err(EXPORT_CACHE_DIRECTORY_CREATE_FAILED);
    }
    for o in print.objects.iter().filter(|o| o.shared.is_none()) {
        let file = dir.join(format!("obj_{}.json", identify(o)));
        let mut data = orca_config::nlohmann::to_string_pretty(&object(o), if pretty { "\t" } else { "" });
        data.push('\n');
        if file.is_symlink() {
            return Err(EXPORT_CACHE_WRITE_FAILED);
        }
        std::fs::write(file, data).map_err(|_| EXPORT_CACHE_WRITE_FAILED)?;
    }
    Ok(())
}
