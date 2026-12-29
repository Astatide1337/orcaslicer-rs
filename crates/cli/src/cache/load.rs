//! Print::load_cached_data. Stage every object before changing the print.
//! v2.5.5 reads legacy Polyline objects, even though its writer emits
//! Polyline3 arrays. A cache miss goes through ordinary slicing.
use super::{hash, identify};
use orca_geometry::{
    BoundingBox, ExPolygon, Point, Point3, Polygon, Polyline3, Surface, SurfaceCollection, SurfaceType,
};
use orca_slicer::print::{Layer, LayerRegion, Print, PrintObject, SupportLayer, VolumeGroup};
use orca_toolpath::{ExtrusionEntity, ExtrusionEntityCollection, ExtrusionLoop, ExtrusionPath, ExtrusionRole};
use serde_json::Value;
use std::path::Path;

fn list<T>(v: &Value, f: impl FnMut(&Value) -> Option<T>) -> Option<Vec<T>> {
    v.as_array()?.iter().map(f).collect()
}
fn index(v: &Value) -> Option<usize> {
    v.as_u64()?.try_into().ok()
}
fn points(v: &Value) -> Option<Vec<Point>> {
    let values = v.as_array()?;
    if !values.len().is_multiple_of(2) {
        return None;
    }
    values.chunks_exact(2).map(|a| Some(Point::new(a[0].as_i64()?, a[1].as_i64()?))).collect()
}
fn polygon(v: &Value) -> Option<Polygon> {
    let pts = points(v)?;
    (pts.len() >= 3).then(|| Polygon::new(pts))
}
fn expolygon(v: &Value) -> Option<ExPolygon> {
    Some(ExPolygon { contour: polygon(&v["contour"])?, holes: list(&v["holes"], polygon)? })
}
fn surfaces(v: &Value) -> Option<SurfaceCollection> {
    Some(SurfaceCollection {
        surfaces: list(v, |s| {
            Some(Surface {
                surface_type: *SurfaceType::ALL.get(index(&s["surface_type"])?)?,
                expolygon: expolygon(&s["expolygon"])?,
                thickness: s["thickness"].as_f64()?,
                thickness_layers: s["thickness_layers"].as_u64()?.try_into().ok()?,
                bridge_angle: s["bridge_angle"].as_f64()?,
                extra_perimeters: s["extra_perimeters"].as_u64()?.try_into().ok()?,
            })
        })?,
    })
}
fn path(v: &Value) -> Option<ExtrusionPath> {
    use ExtrusionRole::*;
    let roles = [
        ExtrusionRole::None,
        Perimeter,
        ExternalPerimeter,
        OverhangPerimeter,
        InternalInfill,
        SolidInfill,
        TopSolidInfill,
        BottomSurface,
        Ironing,
        BridgeInfill,
        InternalBridgeInfill,
        GapFill,
        Skirt,
        Brim,
        SupportMaterial,
        SupportMaterialInterface,
        SupportTransition,
        WipeTower,
        Custom,
        Mixed,
    ];
    let role = *roles.get(index(&v["role"])?)?;
    let poly = &v["polyline"];
    let pts = points(&poly["points"])?;
    if pts.len() < 2 {
        return Option::None;
    }
    let line = Polyline3 { points: pts.into_iter().map(|p| Point3::new(p.x, p.y, 0)).collect(), ..Default::default() };
    let mut path = ExtrusionPath::new(
        line,
        role,
        v["mm3_per_mm"].as_f64()?,
        v["width"].as_f64()? as f32,
        v["height"].as_f64()? as f32,
    );
    path.no_extrusion = v["no_extrusion"].as_bool()?;
    Some(path)
}
fn entity(v: &Value) -> Option<ExtrusionEntity> {
    Some(match v["entity_type"].as_str()? {
        "collection" => ExtrusionEntity::Collection(collection(v)?),
        "path" => ExtrusionEntity::Path(path(&v["paths"][0])?),
        kind @ ("multipath" | "loop") => {
            let paths = list(&v["paths"], path)?;
            if paths.is_empty() {
                return None;
            }
            if kind == "loop" {
                ExtrusionEntity::Loop(ExtrusionLoop {
                    paths,
                    loop_role: v["loop_role"].as_u64()?.try_into().ok()?,
                    ..Default::default()
                })
            } else {
                ExtrusionEntity::MultiPath { paths, can_reverse: true, inset_idx: -1 }
            }
        }
        _ => return None,
    })
}
fn collection(v: &Value) -> Option<ExtrusionEntityCollection> {
    Some(ExtrusionEntityCollection {
        entities: list(&v["entities"], entity)?,
        no_sort: v["no_sort"].as_bool()?,
        ..Default::default()
    })
}
fn region(v: &Value) -> Option<LayerRegion> {
    Some(LayerRegion {
        slices: surfaces(&v["slices"])?,
        raw_slices: list(&v["raw_slices"], expolygon)?,
        perimeters: collection(&v["perimeters"])?,
        thin_fills: collection(&v["thin_fills"])?,
        fills: collection(&v["fills"])?,
        fill_surfaces: surfaces(&v["fill_surfaces"])?,
        fill_expolygons: list(&v["fill_expolygons"], expolygon)?,
        fill_no_overlap_expolygons: list(&v["fill_no_overlap_expolygons"], expolygon)?,
    })
}
fn layer(v: &Value, hashes: &[u64]) -> Option<Layer> {
    let rs = v["layer_regions"].as_array()?;
    if rs.len() != hashes.len() || !rs.iter().zip(hashes).all(|(r, h)| r["config_hash"].as_u64() == Some(*h)) {
        return None;
    }
    let lslices = list(&v["sliced_polygons"], expolygon)?;
    let lslices_bboxes = list(&v["sliced_bboxes"], |b| {
        Some(BoundingBox::new(Point::new(b[0].as_i64()?, b[1].as_i64()?), Point::new(b[2].as_i64()?, b[3].as_i64()?)))
    })?;
    if lslices.len() != lslices_bboxes.len() {
        return None;
    }
    Some(Layer {
        id: index(&v["layer_id"])?,
        print_z: v["print_z"].as_f64()?,
        slice_z: v["slice_z"].as_f64()?,
        height: v["height"].as_f64()?,
        regions: list(&v["layer_regions"], region)?,
        lslices,
        lslices_bboxes,
        overhangs_for_lift: list(&v["overhang_polygons"], expolygon)?,
        ..Default::default()
    })
}
fn support(v: &Value) -> Option<SupportLayer> {
    Some(SupportLayer {
        id: index(&v["layer_id"])?,
        print_z: v["print_z"].as_f64()?,
        height: v["height"].as_f64()?,
        interface_id: index(&v["interface_id"])?,
        islands: list(&v["support_islands"], expolygon)?,
        fills: collection(&v["support_fills"])?,
        tree: None,
    })
}
struct Cached {
    layers: Vec<Layer>,
    supports: Vec<SupportLayer>,
    groups: Vec<VolumeGroup>,
}
fn read(o: &PrintObject, v: &Value) -> Option<Cached> {
    v["name"].as_str()?;
    index(&v["identify_id"])?;
    let hashes: Vec<_> = o.regions.all.iter().map(|r| hash::region(&r.config)).collect();
    let layers = list(&v["layers"], |l| layer(l, &hashes))?;
    if layers.is_empty() || layers.windows(2).any(|w| w[0].print_z >= w[1].print_z) {
        return None;
    }
    let groups = list(&v["first_layer_groups"], |g| {
        let volumes = list(&g["volume_ids"], index)?;
        if volumes.iter().any(|&i| i >= o.model.volumes.len()) {
            return None;
        }
        Some(VolumeGroup { id: index(&g["group_id"])?, volumes, slices: list(&g["slices"], expolygon)? })
    })?;
    Some(Cached { layers, supports: list(&v["support_layers"], support)?, groups })
}
pub fn load(print: &mut Print, dir: &Path) -> Option<Vec<bool>> {
    if !dir.is_dir() {
        return None;
    }
    let mut objects = Vec::new();
    for (i, o) in print.objects.iter().enumerate() {
        let file = dir.join(format!("obj_{}.json", identify(o)));
        if !file.exists() {
            continue;
        }
        let data = std::fs::read(file).ok()?;
        objects.push((i, read(o, &serde_json::from_slice(&data).ok()?)?));
    }
    let mut loaded = vec![false; print.objects.len()];
    for (i, c) in objects {
        let o = &mut print.objects[i];
        o.layers = c.layers.into();
        o.support_layers = c.supports.into();
        o.first_layer_groups = c.groups;
        loaded[i] = true;
    }
    Some(loaded)
}

#[test]
fn reference_layer_formats() {
    // The current writer emits [x,y,z] triples. The older reader takes
    // flattened XY coordinates, then promotes them back to triples.
    fn legacy(v: &mut Value) {
        match v {
            Value::Array(a) => a.iter_mut().for_each(legacy),
            Value::Object(map) => {
                if let Some(polyline) = map.get_mut("polyline") {
                    let mut xy = Vec::new();
                    for point in polyline.as_array().unwrap() {
                        assert_eq!(point[2], 0);
                        xy.extend([point[0].clone(), point[1].clone()]);
                    }
                    *polyline = serde_json::json!({"points": xy, "arc_fitting": []});
                } else {
                    map.values_mut().for_each(legacy);
                }
            }
            _ => {}
        }
    }
    let data: Value =
        serde_json::from_str(include_str!("../../../../oracle/export/cases/s9302_30/obj_22.json")).unwrap();
    for source in data["layers"].as_array().unwrap() {
        let hash = source["layer_regions"][0]["config_hash"].as_u64().unwrap();
        assert!(layer(source, &[hash]).is_none());
        let mut old = source.clone();
        legacy(&mut old);
        assert!(layer(&old, &[hash ^ 1]).is_none());
        let loaded = layer(&old, &[hash]).unwrap();
        assert_eq!(super::layer(&loaded, &[hash]), *source);
    }
}
