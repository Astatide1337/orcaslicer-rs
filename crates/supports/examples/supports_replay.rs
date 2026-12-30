use orca_geometry::{ExPolygon, Point, Polygon};
use orca_slicer::{print::Layer, slicing::SlicingParameters};
use orca_supports::*;
use serde_json::{Value as V, json};
use std::io::{self, BufRead};

fn number(v: &V) -> f64 {
    f64::from_bits(v.as_u64().unwrap())
}
fn array(v: &V) -> &[V] {
    v.as_array().unwrap()
}
fn paths(v: &V) -> Vec<Polygon> {
    array(v)
        .iter()
        .map(|p| Polygon {
            points: array(p).iter().map(|q| Point::new(q[0].as_i64().unwrap(), q[1].as_i64().unwrap())).collect(),
        })
        .collect()
}
fn dump(ps: &[Polygon]) -> V {
    json!(ps.iter().map(|p| p.points.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>()).collect::<Vec<_>>())
}
fn output(ls: &[GeneratorLayer]) -> Vec<V> {
    ls.iter()
        .map(|l| json!([l.print_z.to_bits(), l.bottom_z.to_bits(), l.height.to_bits(), l.bridging, dump(&l.polygons)]))
        .collect()
}
fn islands(v: &V) -> Vec<ExPolygon> {
    array(v)
        .iter()
        .map(|ex| {
            let mut ps = paths(ex).into_iter();
            ExPolygon { contour: ps.next().unwrap(), holes: ps.collect() }
        })
        .collect()
}
fn parameters(v: &V, p: &SlicingParameters, object: &[Layer]) -> (SupportParameters, Option<V>) {
    use orca_config::{
        DynamicConfig, SubstitutionContext, SubstitutionRule, defs,
        static_config::{FullPrintConfig, StaticConfig},
    };
    let mut config = DynamicConfig::new(&defs::PRINT_CONFIG);
    for (key, value) in v["config"].as_object().unwrap() {
        let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
        config.set_deserialize(key, value.as_str().unwrap(), &mut context).unwrap();
    }
    let mut full = FullPrintConfig::default();
    full.apply(&config).unwrap();
    let extruders: Vec<_> = array(&v["extra"][3]).iter().map(|x| x.as_u64().unwrap() as u32).collect();
    let ratios: Vec<_> = array(&v["ratios"]).iter().map(number).collect();
    let q = SupportParameters::new(
        &full.print,
        ObjectSettings {
            config: &full.object,
            slicing: p,
            layers: object,
            extruders: &extruders,
            bridge_ratios: &ratios,
            scale: orca_geometry::Scale::Standard,
            bambu: v["extra"][2] == true,
        },
    )
    .unwrap();
    let tree = v.get("tree").map(|t| {
        use tree::{Avoidance, TreeModelVolumes, TreeSettings};
        let s = TreeSettings::new(
            &full.print,
            &full.object,
            p,
            q.base.scaled_width(orca_geometry::Scale::Standard),
            number(&t[1]),
        );
        let masks: Vec<_> = array(&t[3]).iter().map(paths).collect();
        let mut volumes = TreeModelVolumes::new(&s, object, &masks, &[]);
        let radius = t[0].as_i64().unwrap();
        let mut data = vec![];
        for i in 0..object.len() + s.raft.len() {
            let mut layer =
                vec![json!(s.layer_z(p, i).to_bits()), json!(s.radius(i, 0.)), json!(s.recommended_min_radius(i))];
            for r in [0, radius] {
                for minimum in [true, false] {
                    layer.push(dump(&volumes.collision(r, minimum)[i]));
                }
            }
            if i > 0 {
                for a in [Avoidance::Slow, Avoidance::FastSafe, Avoidance::Fast] {
                    layer.push(dump(&volumes.avoidance(radius, a, false, true)[i]));
                }
                for minimum in [false, true] {
                    layer.push(dump(volumes.wall(radius, i, minimum)));
                }
                if s.on_model {
                    layer.push(dump(&volumes.placeable(radius)[i]));
                    layer.push(dump(&volumes.avoidance(radius, Avoidance::Fast, true, true)[i]));
                }
            }
            data.push(layer);
        }
        json!(data)
    });
    (q, tree)
}
fn settings(q: &SupportParameters) -> V {
    let bits = |x: f32| (x as f64).to_bits();
    let flow = |f: orca_toolpath::Flow| {
        json!([bits(f.width), bits(f.height), bits(f.spacing), bits(f.nozzle_diameter), f.bridge])
    };
    json!([
        flow(q.first),
        flow(q.base),
        flow(q.interface),
        flow(q.bottom),
        flow(q.raft),
        flow(q.ironing_flow),
        q.width.to_bits(),
        q.can_merge,
        q.min_height.to_bits(),
        q.gap_xy.to_bits(),
        q.first_gap.to_bits(),
        bits(q.base_angle),
        bits(q.interface_angle),
        q.top_spacing.to_bits(),
        q.bottom_spacing.to_bits(),
        q.top_density.to_bits(),
        q.bottom_density.to_bits(),
        q.raft_density.to_bits(),
        q.spacing.to_bits(),
        q.density.to_bits(),
        q.style as i32,
        q.base_pattern as i32,
        q.interface_pattern as i32,
        q.raft_pattern as i32,
        q.contact_pattern as i32,
        q.sheath,
        q.double_wall_area.to_bits(),
        bits(q.raft_first_angle),
        bits(q.raft_base_angle),
        bits(q.raft_angle),
        bits(q.raft_interface_angle(0)),
        bits(q.raft_interface_angle(1)),
        bits(q.support_interface_angle(0)),
        bits(q.support_interface_angle(1)),
        q.independent,
        q.ironing,
        q.ironing_pattern as i32,
        bits(q.ironing_spacing)
    ])
}
fn model_paths(
    r: &V,
    elapsed: &mut std::time::Duration,
    object: &mut [Layer],
    clearance: &mut Vec<BridgeClearance>,
) -> V {
    use orca_config::{
        DynamicConfig, SubstitutionContext, SubstitutionRule, defs,
        static_config::{FullPrintConfig, StaticConfig},
    };
    use orca_mesh::its_make_cube;
    use orca_model::{Model, ModelVolumeType::*};
    use orca_slicer::print::Print;
    let mut model = Model::default();
    // The reference calls add_volume with modify_to_center_geometry disabled.
    fn volume(
        o: &mut orca_model::ModelObject,
        mesh: orca_mesh::IndexedTriangleSet,
        kind: orca_model::ModelVolumeType,
    ) -> &mut orca_model::ModelVolume {
        let v = o.add_volume(mesh.clone(), kind);
        v.mesh = std::sync::Arc::new(mesh);
        v.transform = Default::default();
        v.source.mesh_offset = [0.; 3];
        v
    }
    let obj = model.add_object();
    let h = r["h"].as_f64().unwrap();
    volume(obj, its_make_cube(5., 8., h), ModelPart);
    let mut roof = its_make_cube(r["w"].as_f64().unwrap(), 8., 1.);
    roof.translate([0., 0., h as f32]);
    let v = volume(obj, roof, ModelPart);
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Disable);
    if r["multi"] == true {
        v.config.set_deserialize("extruder", "2", &mut ctx).unwrap();
    }
    if let Some(paint) = r["paint"].as_str() {
        assert!(v.supported_facets.set_triangle_from_string(r["face"].as_u64().unwrap_or(0) as usize, paint));
    }
    if r["bridge"] == true {
        let mut pier = its_make_cube(2., 8., h);
        pier.translate([(r["w"].as_f64().unwrap() - 2.) as f32, 0., 0.]);
        volume(obj, pier, ModelPart);
    }
    if r["ledge"] == true {
        volume(obj, its_make_cube(9., 8., 0.4), ModelPart);
    }
    if r["hole"] == true {
        let mut hole = its_make_cube(1.5, 2., h + 2.);
        hole.translate([6., 3., 0.]);
        volume(obj, hole, NegativeVolume);
    }
    if let Some(modifier) = r.get("modifier") {
        let mut m = its_make_cube(2., 4., h + 1.);
        m.translate([6., 2., 0.]);
        volume(obj, m, if modifier == "block" { SupportBlocker } else { SupportEnforcer });
    }
    let mut tr = orca_geometry::Transformation::default();
    tr.set_offset([100., 100., 0.]);
    obj.add_instance(tr);
    let mut config = DynamicConfig::new(&defs::PRINT_CONFIG);
    for key in FullPrintConfig::keys() {
        config.insert(key, defs::PRINT_CONFIG.get(key).unwrap().default_option());
    }
    for (key, value) in r["config"].as_object().unwrap() {
        config.set_deserialize(key, value.as_str().unwrap(), &mut ctx).unwrap();
    }
    let mut print = Print::default();
    print.apply(model, config).unwrap();
    let o = &mut print.objects[0];
    o.slice(&print.settings).unwrap();
    o.make_perimeters(&print.settings, 1000).unwrap();
    o.detect_surfaces_type(&print.settings).unwrap();
    if let Some(shear) = r["belt"].as_f64() {
        use orca_slicer::slicing::BeltAxis;
        o.slicing.belt_floor_shear_factor = shear;
        o.slicing.belt_floor_from_axis = if r["axis"] == 0 { BeltAxis::X } else { BeltAxis::Y };
        o.slicing.belt_floor_z_shift = r["shift"].as_f64().unwrap();
    }
    let started = std::time::Instant::now();
    let masks = Annotations::from_object(o, print.settings.scale);
    if r["tree_generation"] == "contacts" || r["tree_generation"] == "columns" {
        let areas = tree_overhangs(&print.settings, o, &masks).unwrap();
        let mut levels =
            plan_tree_layers(o, print.settings.config.independent_support_layer_height, tree_contacts(o, &areas));
        if r["tree_generation"] == "columns" {
            drop_nodes(&print.settings, o, &mut levels).unwrap();
        }
        *elapsed += started.elapsed();
        let mut result = vec![];
        for (i, layer) in levels.iter().enumerate() {
            for n in &layer.contacts {
                result.push(json!([
                    i,
                    n.position.x,
                    n.position.y,
                    n.print_z.to_bits(),
                    n.height.to_bits(),
                    n.radius.to_bits(),
                    n.distance_to_top,
                    n.roof_layers,
                    n.corner,
                    n.sharp,
                    n.polygon,
                    n.distance_mm.to_bits(),
                    dump(&n.overhang.contours().cloned().collect::<Vec<_>>())
                ]));
            }
        }
        return json!([
            levels.iter().map(|l| json!([l.print_z.to_bits(), l.height.to_bits(), l.object_layer])).collect::<Vec<_>>(),
            result
        ]);
    }
    if r["tree_generation"] == "overhangs" {
        let areas = tree_overhangs(&print.settings, o, &masks).unwrap();
        *elapsed += started.elapsed();
        return json!(
            areas
                .iter()
                .zip(&o.layers)
                .filter(|(a, _)| a.areas().next().is_some())
                .map(|(a, l)| json!([
                    l.id,
                    dump(&a.areas().flat_map(ExPolygon::contours).cloned().collect::<Vec<_>>())
                ]))
                .collect::<Vec<_>>()
        );
    }
    let layers = match generate(&print.settings, o, &masks) {
        Ok(layers) => layers,
        Err(orca_slicer::print::Error::Unported(stage)) if r["tree_generation"] == "full" => {
            *elapsed += started.elapsed();
            return json!({"unported":stage});
        }
        Err(e) => panic!("{e}"),
    };
    *elapsed += started.elapsed();
    if r["tree_generation"] == "full" {
        return json!(
            layers
                .iter()
                .map(|l| json!([
                    l.print_z.to_bits(),
                    l.height.to_bits(),
                    l.interface_id,
                    dump(&l.islands.iter().flat_map(ExPolygon::contours).cloned().collect::<Vec<_>>()),
                    entities(&l.fills)
                ]))
                .collect::<Vec<_>>()
        );
    }
    if o.config.thick_bridges {
        for (layer, typed) in object.iter_mut().zip(&mut o.layers) {
            layer.regions = std::mem::take(&mut typed.regions);
        }
        clearance.extend(o.regions.all.iter().map(|r| BridgeClearance {
            height: r.bridging_height_average(&print.settings.config),
            walls: r.config.detect_overhang_wall,
        }));
    }
    json!(
        layers
            .iter()
            .map(|l| json!([
                dump(&l.islands.iter().flat_map(ExPolygon::contours).cloned().collect::<Vec<_>>()),
                entities(&l.fills)
            ]))
            .collect::<Vec<_>>()
    )
}

fn replay(v: &V, elapsed: &mut std::time::Duration) -> V {
    if v.get("tree_generation").is_some() {
        return model_paths(v, elapsed, &mut [], &mut vec![]);
    }
    let s = &v["settings"];
    let g = &v["gaps"];
    let r = &v["raft_params"];
    let n = |v: &V| v.as_u64().unwrap() as usize;
    let p = SlicingParameters {
        first_object_layer_height: v.get("tree").map_or(0., |t| number(&t[2])),
        layer_height: number(&v["extra"][0]),
        zero_gap_interface_bottom: v["extra"][1] == true,
        base_raft_layers: n(&r[0]),
        interface_raft_layers: n(&r[1]),
        contact_raft_layer_height: number(&v["contact_height"]),
        base_raft_layer_height: number(&r[2]),
        interface_raft_layer_height: number(&r[3]),
        first_print_layer_height: number(&s[0]),
        raft_interface_top_z: number(&s[1]),
        object_print_z_min: number(&s[2]),
        max_support_layer_height: number(&s[3]),
        zero_gap_interface_top: s[4].as_bool().unwrap(),
        gap_support_object: number(&g[0]),
        gap_object_support: number(&g[1]),
        raft_contact_top_z: number(&g[2]),
        ..Default::default()
    };
    let mut object: Vec<_> = array(&v["object"])
        .iter()
        .map(|l| Layer { print_z: number(&l[0]), height: number(&l[1]), lslices: islands(&l[2]), ..Default::default() })
        .collect();
    let mut clearance = vec![];
    let generated = v.get("request").map(|r| model_paths(r, elapsed, &mut object, &mut clearance));
    let (q, tree) = parameters(v, &p, &object);
    let sharp =
        if v["raft"] != 0 { raft_sharp_tails(&object, number(&v["width"])) } else { vec![vec![]; object.len()] };
    let covered = if s[7] == true { buildplate_covered(&object) } else { vec![] };
    let mut out = json!({"covered":covered.iter().map(|x|dump(x)).collect::<Vec<_>>()});
    let surfaces: Vec<_> = v["surfaces"].as_array().into_iter().flatten().map(paths).collect();
    let projection = Projection {
        bridges: &clearance,
        slicing: &p,
        support: &q,
        object: &object,
        covered: &covered,
        sharp: &sharp,
        surfaces: &surfaces,
    };
    let mut projected = Vec::new();
    if let Some(tree) = tree {
        out["tree"] = tree;
    }
    out["parameters"] = settings(&q);
    let counts = q.counts;
    out["interface_params"] = json!([counts.top, counts.bottom, counts.top_base, counts.bottom_base]);
    let d = &v["detection"];
    let mut candidates = Vec::new();
    let mut detected = Vec::new();
    for (k, m) in array(&v["regions"]).iter().enumerate() {
        let i = k + usize::from(!p.has_raft());
        let regions: Vec<_> = array(&m[0])
            .iter()
            .map(|r| Region {
                slices: paths(&r[0]),
                raw: islands(&r[3]),
                width: number(&r[1]) as f32,
                overlap: number(&r[2]) as f32,
                bridges: r.get(4).map(|b| {
                    let lines: Vec<_> =
                        paths(&b[0]).into_iter().map(|p| orca_geometry::Polyline::new(p.points)).collect();
                    BridgeGeometry {
                        perimeters: &lines,
                        surfaces: &[],
                        unsupported: &[],
                        nozzle: number(&b[1]) as f32,
                        perimeter_width: number(&r[1]) as f32,
                        bridge_width: number(&b[2]) as f32,
                    }
                    .mask(&object[i - 1].lslices)
                }),
            })
            .collect();
        let blockers = paths(&m[1]);
        let enforcers = paths(&m[2]);
        let detector = Detection {
            regions: &regions,
            blockers: &blockers,
            enforcers: &enforcers,
            covered: covered.get(i).map(Vec::as_slice),
            automatic: d[4] == true,
            enforce: i < n(&d[1]),
            angle: n(&d[0]) as i32,
            slope: q.slope,
            expansion: number(&d[2]) as f32,
            raft_expansion: number(&d[3]) as f32,
        };
        let lower = i.checked_sub(1).map(|j| (object[j].lslices.as_slice(), object[j].height));
        let c = detector.detect(&object[i].lslices, lower);
        if !c.contact.is_empty() || !c.overhang.is_empty() {
            let bridge = m.get(3).map_or(0., number);
            for mut layer in
                top_contact_layers(&p, &object, i, q.independent, q.min_height, (bridge > 0.).then_some(bridge))
            {
                layer.polygons = c.contact.clone();

                let mut filled = layer.clone();
                let mut raw = c.overhang.clone();
                raw.extend_from_slice(&c.enforced);
                filled.overhang = Some(raw);
                if !c.enforced.is_empty() {
                    filled.enforcer = Some(c.enforced.clone());
                }
                projection.fill_contact(&mut filled, &c.margin, c.min_width);
                projected.push(filled);
                if !c.contact.is_empty() {
                    candidates.push(layer);
                }
            }
        }
        detected.push(json!([dump(&c.overhang), dump(&c.contact), dump(&c.enforced), (c.min_width as f64).to_bits()]));
    }
    let merged = merge_contact_layers(candidates, p.first_print_layer_height, q.min_height);
    out["candidates"] = json!(output(&merged));
    out["detection"] = json!(detected);
    out["sharp"] = json!(
        sharp
            .iter()
            .map(|es| dump(&es.iter().flat_map(ExPolygon::contours).cloned().collect::<Vec<_>>()))
            .collect::<Vec<_>>()
    );
    let (mut top, mut bottom, areas) = {
        let top = merge_contact_layers(projected, p.first_print_layer_height, q.min_height);
        let (bottom, areas) = projection.project_contacts(&top);
        out["projected_top"] = json!(output(&top));
        out["overhangs"] = json!(top.iter().map(|l| l.overhang.as_deref().map(dump)).collect::<Vec<_>>());
        out["bottom"] = json!(output(&bottom));
        out["areas"] = json!(areas.iter().map(|ps| dump(ps)).collect::<Vec<_>>());
        (top, bottom, areas)
    };
    let mut mid = intermediate_layers(&p, &object, &bottom, &mut top, !q.independent, q.min_height);
    generate_base_layers(
        &p,
        &object,
        &bottom,
        &top,
        &mut mid,
        BaseAreas { bridges: &clearance, projected: &areas, sharp_tails: &sharp, gap_xy: q.gap_xy },
    );
    trim_top_contacts(&bottom, &mut top);
    out["mid"] = json!(output(&mid));
    out["top"] = json!(output(&top));
    let (mut interfaces, mut base_interfaces) =
        q.generate_interfaces(orca_geometry::Scale::Standard, &bottom, &top, &mut mid);
    let brim =
        if p.has_raft() { vec![] } else { brim_mask(&object[0].lslices, orca_config::enums::BrimType::AutoBrim, 0.) };
    let settings = RaftSettings {
        first_layer_gap: q.first_gap,
        expansion: number(&r[5]),
        scaled_width: q.first.scaled_width(orca_geometry::Scale::Standard),
        object: &object[0].lslices,
        brim: &brim,
    };
    let mut raft = raft_base(&p, settings, &mut top, &mut interfaces, &mut base_interfaces, &mut mid);
    out["raft"] = json!(output(&raft));
    out["columns"] = json!(raft.iter().map(|l| l.contact.as_deref().map(dump)).collect::<Vec<_>>());
    out["interfaces"] = json!(output(&interfaces));
    out["base_interfaces"] = json!(output(&base_interfaces));
    out["base"] = json!(output(&mid));
    out["contacts"] = json!(output(&top));
    let mut all: Vec<_> = raft
        .iter_mut()
        .chain(&mut bottom)
        .chain(&mut top)
        .chain(&mut mid)
        .chain(&mut interfaces)
        .map(|l| (l, false))
        .chain(base_interfaces.iter_mut().map(|l| (l, true)))
        .collect();
    let mut installed = install_layers(&mut all);
    out["installed"] = json!(
        installed.iter().map(|l| json!([l.print_z.to_bits(), l.height.to_bits(), l.interface_id])).collect::<Vec<_>>()
    );
    q.toolpaths(
        &p,
        &mut installed,
        LayerGroups {
            raft: &raft,
            bottom: &mut bottom,
            top: &mut top,
            base: &mut mid,
            interfaces: &mut interfaces,
            transitions: &mut base_interfaces,
        },
    )
    .unwrap();
    out["toolpaths"] = json!(
        installed
            .iter()
            .map(|l| json!([
                dump(&l.islands.iter().flat_map(ExPolygon::contours).cloned().collect::<Vec<_>>()),
                entities(&l.fills)
            ]))
            .collect::<Vec<_>>()
    );
    if let Some(result) = generated {
        out["generated"] = result;
    }
    out
}
fn path(p: &orca_toolpath::ExtrusionPath) -> V {
    json!([
        p.role as i32,
        p.can_reverse,
        p.mm3_per_mm.to_bits(),
        (p.width as f64).to_bits(),
        (p.height as f64).to_bits(),
        p.polyline.points.iter().map(|pt| [pt.x, pt.y, pt.z]).collect::<Vec<_>>()
    ])
}
fn entities(c: &orca_toolpath::ExtrusionEntityCollection) -> V {
    use orca_toolpath::ExtrusionEntity as E;
    let children: Vec<_> = c
        .entities
        .iter()
        .map(|e| match e {
            E::Path(p) => path(p),
            E::Collection(col) => entities(col),
            E::MultiPath { paths, can_reverse, .. } => {
                json!(["multi", can_reverse, paths.iter().map(path).collect::<Vec<_>>()])
            }
            E::Loop(l) => json!(["loop", l.loop_role, l.paths.iter().map(path).collect::<Vec<_>>()]),
        })
        .collect();
    json!([c.no_sort, !c.no_sort && c.is_reverse, children])
}
fn main() {
    let mut elapsed = std::time::Duration::ZERO;
    for line in io::stdin().lock().lines() {
        println!("{}", replay(&serde_json::from_str(&line.unwrap()).unwrap(), &mut elapsed));
    }
    eprintln!("Rust supports {elapsed:?}");
}
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference() {
    compare(include_bytes!("../tests/tree.zlib"));
    compare(include_bytes!("../tests/supports.zlib"));
}
#[cfg(test)]
fn compare(data: &[u8]) {
    let fixture = miniz_oxide::inflate::decompress_to_vec_zlib(data).unwrap();
    let mut lines = std::str::from_utf8(&fixture).unwrap().lines();
    while let Some(line) = lines.next() {
        assert_eq!(
            replay(&serde_json::from_str(line).unwrap(), &mut std::time::Duration::default()).to_string(),
            lines.next().unwrap()
        );
    }
}
