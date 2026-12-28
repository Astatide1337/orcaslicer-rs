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
fn layers(v: &V, kind: Kind) -> Vec<GeneratorLayer> {
    array(v)
        .iter()
        .map(|l| GeneratorLayer {
            kind,
            print_z: number(&l[0]),
            bottom_z: number(&l[1]),
            height: number(&l[2]),
            bridging: l[3].as_bool().unwrap(),
            polygons: paths(&l[4]),
            ..Default::default()
        })
        .collect()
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
fn replay(v: &V, elapsed: &mut std::time::Duration) -> V {
    use std::time::Instant;
    let s = &v["settings"];
    let g = &v["gaps"];
    let r = &v["raft_params"];
    let n = |v: &V| v.as_u64().unwrap() as usize;
    let p = SlicingParameters {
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
    let object: Vec<_> = array(&v["object"])
        .iter()
        .map(|l| Layer { print_z: number(&l[0]), height: number(&l[1]), lslices: islands(&l[2]), ..Default::default() })
        .collect();
    let sharp =
        if v["raft"] != 0 { raft_sharp_tails(&object, number(&v["width"])) } else { vec![vec![]; object.len()] };
    let start = Instant::now();
    let covered = if s[7] == true { buildplate_covered(&object) } else { vec![] };
    *elapsed += start.elapsed();
    let mut top = layers(&v["top"], Kind::TopContact);
    let mut bottom = layers(&v["bottom"], Kind::BottomContact);
    let areas: Vec<_> = v["areas"].as_array().into_iter().flatten().map(paths).collect();
    let start = Instant::now();
    let mut mid = intermediate_layers(&p, &object, &bottom, &mut top, s[5] == true, number(&s[6]));
    generate_base_layers(
        &p,
        &object,
        &bottom,
        &top,
        &mut mid,
        BaseAreas { projected: &areas, sharp_tails: &sharp, gap_xy: number(&g[3]) },
    );
    trim_top_contacts(&bottom, &mut top);
    *elapsed += start.elapsed();
    let mut out =
        json!({"covered":covered.iter().map(|x| dump(x)).collect::<Vec<_>>(),"top":output(&top),"mid":output(&mid)});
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
                bridges: None,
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
            expansion: number(&d[2]) as f32,
            raft_expansion: number(&d[3]) as f32,
        };
        let lower = i.checked_sub(1).map(|j| (object[j].lslices.as_slice(), object[j].height));
        let start = Instant::now();
        let c = detector.detect(&object[i].lslices, lower);
        if !c.contact.is_empty() {
            let bridge = number(&m[3]);
            for mut layer in
                top_contact_layers(&p, &object, i, s[5] == false, number(&s[6]), (bridge > 0.).then_some(bridge))
            {
                layer.polygons = c.contact.clone();
                candidates.push(layer);
            }
        }
        *elapsed += start.elapsed();
        detected.push(json!([dump(&c.overhang), dump(&c.contact), dump(&c.enforced), (c.min_width as f64).to_bits()]));
    }
    let start = Instant::now();
    let merged = merge_contact_layers(candidates, p.first_print_layer_height, number(&s[6]));
    *elapsed += start.elapsed();
    out["candidates"] = json!(output(&merged));
    out["detection"] = json!(detected);
    out["sharp"] = json!(
        sharp
            .iter()
            .map(|es| dump(&es.iter().flat_map(ExPolygon::contours).cloned().collect::<Vec<_>>()))
            .collect::<Vec<_>>()
    );
    let (mut interfaces, mut base_interfaces) = if let Some(snug) = v.get("snug") {
        mid = layers(&snug[0], Kind::Base);
        let mut dense = layers(&snug[1], Kind::BottomInterface);
        for (l, k) in dense.iter_mut().zip(array(&v["kinds"])) {
            if k == true {
                l.kind = Kind::TopInterface;
            }
        }
        (dense, layers(&snug[2], Kind::Base))
    } else {
        let c = &v["interface_params"];
        let counts = InterfaceCounts { top: n(&c[0]), bottom: n(&c[1]), top_base: n(&c[2]), bottom_base: n(&c[3]) };
        let start = Instant::now();
        let result = grid_interfaces(counts, &bottom, &top, &mut mid);
        *elapsed += start.elapsed();
        result
    };
    let settings = RaftSettings {
        first_layer_gap: number(&r[4]),
        expansion: number(&r[5]),
        scaled_width: r[6].as_i64().unwrap(),
        object: &object[0].lslices,
        brim: &[],
    };
    let start = Instant::now();
    let mut raft = raft_base(&p, settings, &mut top, &mut interfaces, &mut base_interfaces, &mut mid);
    *elapsed += start.elapsed();
    out["raft"] = json!(output(&raft));
    out["columns"] = json!(raft.iter().map(|l| l.contact.as_deref().map(dump)).collect::<Vec<_>>());
    out["interfaces"] = json!(output(&interfaces));
    out["base_interfaces"] = json!(output(&base_interfaces));
    out["base"] = json!(output(&mid));
    out["contacts"] = json!(output(&top));
    let start = Instant::now();
    let mut all: Vec<_> = raft
        .iter_mut()
        .chain(&mut bottom)
        .chain(&mut top)
        .chain(&mut mid)
        .chain(&mut interfaces)
        .map(|l| (l, false))
        .chain(base_interfaces.iter_mut().map(|l| (l, true)))
        .collect();
    let installed = install_layers(&mut all);
    *elapsed += start.elapsed();
    out["installed"] = json!(
        installed.iter().map(|l| json!([l.print_z.to_bits(), l.height.to_bits(), l.interface_id])).collect::<Vec<_>>()
    );
    out
}
fn main() {
    let mut elapsed = std::time::Duration::ZERO;
    for line in io::stdin().lock().lines() {
        println!("{}", replay(&serde_json::from_str(&line.unwrap()).unwrap(), &mut elapsed));
    }
    eprintln!("Rust layer operations {elapsed:?}");
}
#[test]
fn reference() {
    let mut lines = include_str!("../tests/supports.txt").lines();
    while let Some(line) = lines.next() {
        assert_eq!(
            replay(&serde_json::from_str(line).unwrap(), &mut std::time::Duration::default()).to_string(),
            lines.next().unwrap()
        );
    }
}
