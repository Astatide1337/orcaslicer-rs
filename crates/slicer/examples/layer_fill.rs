//! Replay prepared layer state from oracle/layer_fill.
mod common;
use orca_toolpath::*;
use std::fmt::Write;
fn emit_path(s: &mut String, p: &ExtrusionPath) {
    assert!(p.polyline.fitting_result.is_empty() && p.z_diffs.is_empty());
    write!(
        s,
        " {}{}{} {} {:x} {} {} {:x} {:x} {:x} {}",
        p.can_reverse as u8,
        p.no_extrusion as u8,
        p.z_contoured as u8,
        p.inset_idx,
        p.overhang_degree.to_bits(),
        p.curve_degree,
        p.role as u8,
        p.width.to_bits(),
        p.height.to_bits(),
        p.mm3_per_mm.to_bits(),
        p.polyline.points.len()
    )
    .unwrap();
    for q in &p.polyline.points {
        write!(s, " {} {} {}", q.x, q.y, q.z).unwrap()
    }
}
fn emit(s: &mut String, c: &ExtrusionEntityCollection) {
    write!(s, " C {} {} {}{}", c.entities.len(), c.inset_idx, c.no_sort as u8, (!c.no_sort && c.is_reverse) as u8)
        .unwrap();
    for e in &c.entities {
        match e {
            ExtrusionEntity::Loop(l) => {
                write!(s, " L {} {} {} {}", l.inset_idx, l.loop_role, l.print_after_infill as u8, l.paths.len())
                    .unwrap();
                for p in &l.paths {
                    emit_path(s, p)
                }
            }
            ExtrusionEntity::Path(p) => {
                s.push_str(" P");
                emit_path(s, p)
            }
            ExtrusionEntity::Collection(c) => emit(s, c),
            ExtrusionEntity::MultiPath { inset_idx, paths, can_reverse } => {
                write!(s, " M {} {} {}", inset_idx, *can_reverse as u8, paths.len()).unwrap();
                for p in paths {
                    emit_path(s, p)
                }
            }
        }
    }
}

use common::{deserialize, read_model};
use orca_config::{
    DynamicConfig, defs,
    static_config::{FullPrintConfig, StaticConfig},
};
use orca_geometry::*;
use orca_slicer::print::*;
use serde_json::{Value, json};

fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn int(v: &Value) -> i64 {
    v.as_i64().unwrap()
}
fn real(v: &Value) -> f64 {
    f64::from_bits(v.as_u64().unwrap())
}
fn polygon(v: &Value) -> ExPolygon {
    let mut rings =
        list(v).iter().map(|r| Polygon::new(list(r).iter().map(|p| Point::new(int(&p[0]), int(&p[1]))).collect()));
    ExPolygon { contour: rings.next().unwrap(), holes: rings.collect() }
}
fn answer(input: &str) -> String {
    let r: Value = serde_json::from_str(input).unwrap();
    let mut print = Print::default();
    if r["large"] == true {
        print.settings.scale = Scale::Large;
    }
    let mut config = DynamicConfig::new(&defs::PRINT_CONFIG);
    for key in FullPrintConfig::keys() {
        config.insert(key, defs::PRINT_CONFIG.get(key).unwrap().default_option());
    }
    deserialize(&mut config, &r["config"]);
    print.apply(read_model(&r["objects"]), config).unwrap();
    let o = &mut print.objects[0];
    let p = &print.settings;
    o.slice(p).unwrap();
    o.separated_body_bboxes = list(&r["boxes"])
        .iter()
        .map(|b| BoundingBox::new(Point::new(int(&b[0]), int(&b[1])), Point::new(int(&b[2]), int(&b[3]))))
        .collect();
    assert_eq!(o.layers.len(), list(&r["layers"]).len());
    for (l, v) in o.layers.iter_mut().zip(list(&r["layers"])) {
        l.lslices = list(&v["slices"]).iter().map(polygon).collect();
        l.lslices_bboxes = l.lslices.iter().map(ExPolygon::extents).collect();
        l.lslices_separated_component_ids = list(&v["ids"]).iter().map(|x| int(x) as usize).collect();
        assert_eq!(l.regions.len(), list(&v["regions"]).len());
        for (reg, data) in l.regions.iter_mut().zip(list(&v["regions"])) {
            reg.slices.surfaces = list(&data["typed"])
                .iter()
                .map(|v| Surface {
                    surface_type: SurfaceType::ALL[int(&v[0]) as usize],
                    expolygon: polygon(&v[1]),
                    ..Default::default()
                })
                .collect();
            reg.fill_no_overlap_expolygons = list(&data["areas"]).iter().map(polygon).collect();
            reg.fill_surfaces.surfaces = list(&data["surfaces"])
                .iter()
                .map(|s| Surface {
                    surface_type: SurfaceType::ALL[int(&s[0]) as usize],
                    thickness: real(&s[1]),
                    thickness_layers: int(&s[2]) as u16,
                    bridge_angle: real(&s[3]),
                    extra_perimeters: int(&s[4]) as u16,
                    expolygon: polygon(&s[5]),
                })
                .collect();
        }
    }
    let mut data = InfillData::default();
    let bridges: Vec<_> = o
        .layers
        .iter()
        .flat_map(|l| {
            l.regions
                .iter()
                .flat_map(|r| &r.fill_surfaces.surfaces)
                .filter(|s| s.surface_type == SurfaceType::InternalBridge)
                .map(move |s| (s, l))
        })
        .collect();
    o.prepare_adaptive_infill_data(p, &bridges, &mut data).unwrap();
    data.fields = o.prepare_adaptive_infill_fields(p);
    data.lightning = o.prepare_lightning_infill_data(p);
    let mut out = vec![];
    for l in &o.layers {
        let lines = l.generate_sparse_infill_polylines_for_anchoring(o, p, &data).unwrap();
        let paths: Vec<Vec<_>> = lines.iter().map(|l| l.points.iter().map(|q| [q.x, q.y]).collect()).collect();
        let groups: Vec<_> = l
            .group_fills(o, p)
            .unwrap()
            .iter()
            .map(|g| {
                let polys: Vec<Vec<Vec<_>>> = g
                    .expolygons
                    .iter()
                    .map(|e| e.contours().map(|ring| ring.points.iter().map(|q| [q.x, q.y]).collect()).collect())
                    .collect();
                let no_overlap: Vec<Vec<Vec<_>>> = g
                    .no_overlap
                    .iter()
                    .map(|e| e.contours().map(|ring| ring.points.iter().map(|q| [q.x, q.y]).collect()).collect())
                    .collect();
                let s = &g.surface;
                let bits = |v: f32| (v as f64).to_bits();
                json!([
                    g.region_id,
                    g.pattern as u32,
                    g.spacing.to_bits(),
                    (g.angle as f64).to_bits(),
                    g.role as u8,
                    polys,
                    g.region_ids,
                    no_overlap,
                    [
                        s.surface_type as u8,
                        s.thickness.to_bits(),
                        s.thickness_layers,
                        s.bridge_angle.to_bits(),
                        s.extra_perimeters
                    ],
                    [
                        g.filament,
                        g.role.is_bridge(),
                        g.fixed,
                        bits(g.density_percent),
                        g.params.multiline,
                        bits(g.params.anchor_length),
                        bits(g.params.anchor_length_max),
                        bits(g.flow.width),
                        bits(g.flow.height),
                        bits(g.flow.nozzle_diameter),
                        bits(g.flow.spacing),
                        g.flow.bridge,
                        bits(g.speed),
                        g.flow_ratio.to_bits(),
                        bits(g.lattice[0]),
                        bits(g.lattice[1]),
                        g.symmetric,
                        g.complete_top,
                        bits(g.depths[1]),
                        bits(g.depths[0]),
                        bits(g.overhang),
                        g.gyroid_optimized,
                        g.adaptive_mode as u32,
                        bits(g.interior_density),
                        g.gradient as u32,
                        g.params.smooth_factor.to_bits(),
                        g.center as u32,
                        g.separated,
                        g.params.order as u32
                    ]
                ])
            })
            .collect();
        let mut fills = String::new();
        for c in l.make_fills(o, p, &data).unwrap() {
            emit(&mut fills, &c)
        }
        let mut ironing = String::new();
        for c in l.make_ironing(o, p).unwrap() {
            emit(&mut ironing, &c)
        }
        out.push(json!([
            calculate_infill_rotation_angle(o, p, l.id, 45., r["rotation"].as_str().unwrap()).to_bits(),
            paths,
            groups,
            fills,
            ironing
        ]));
    }
    Value::Array(out).to_string()
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", answer(&line.unwrap()))
    }
}
#[test]
fn reference() {
    for line in include_str!("../tests/layer_fill.txt").lines() {
        let (input, expected) = line.split_once('\t').unwrap();
        assert_eq!(answer(input), expected)
    }
}
