use orca_config::FloatOrPercent;
use orca_geometry::{Point, Polyline3, Scale};
use orca_toolpath::*;
use std::{fmt::Write, io};
fn replay(line: &str) -> String {
    use FlowRole::*;
    let mut input = line.split_whitespace();
    macro_rules! read {
        () => {
            input.next().unwrap().parse().unwrap()
        };
    }
    let roles = [
        ExternalPerimeter,
        Perimeter,
        Infill,
        SolidInfill,
        TopSolidInfill,
        SupportMaterial,
        SupportMaterialInterface,
        SupportTransition,
    ];
    let role: usize = read!();
    let mode: u8 = read!();
    let nozzle: f32 = read!();
    let h = read!();
    let w = read!();
    let r: f64 = read!();
    let n: usize = read!();
    let s = Scale::Standard;
    let f = Flow::new_from_config_width(roles[role], FloatOrPercent::new(w, w > 0.), nozzle, h).unwrap();
    let f = match mode {
        1 => f.with_flow_ratio(r).unwrap(),
        2 => Flow::bridging_flow(nozzle, nozzle).with_spacing((nozzle as f64 * r) as f32).unwrap(),
        3 => f.with_spacing(f.spacing + h).unwrap(),
        _ => f,
    };
    let area = f.mm3_per_mm().unwrap();
    let mut out = format!(
        "{:x} {:x} {:x} {:x} {:x}",
        f.width.to_bits(),
        f.height.to_bits(),
        f.spacing.to_bits(),
        area.to_bits(),
        f.scaled_elephant_foot_spacing(s)
    );
    let mut entities = Vec::new();
    let mut paths = vec![];
    let mut lines = vec![];
    for _ in 0..n {
        let a = Point::new(read!(), read!()).with_z(0);
        let b = Point::new(read!(), read!()).with_z(0);
        let k: u8 = read!();
        let mut p =
            ExtrusionPath::new(Polyline3::new(vec![a, b]), ExtrusionRole::InternalInfill, area, f.width, f.height);
        paths.push(p.clone());
        lines.push(p.polyline.to_polyline());
        p.can_reverse = k != 1;
        entities.push(if k == 2 {
            p.polyline.points.push(a);
            ExtrusionEntity::Loop(ExtrusionLoop { paths: vec![p], ..Default::default() })
        } else {
            ExtrusionEntity::Path(p)
        });
    }
    let start = Some(Point::new(0, 0));
    for (i, r) in chain_extrusion_paths(&paths, start, s) {
        write!(out, " {i:x}{}", r as u8).unwrap()
    }
    let mut wipes = vec![];
    ExtrusionAttributes { role: ExtrusionRole::InternalInfill, mm3_per_mm: area, width: f.width, height: f.height }
        .append_paths_with_wipe(&mut wipes, &lines, s);
    for e in wipes {
        write!(out, " {:x}", e.paths().len()).unwrap();
        for p in e.paths() {
            write!(out, "{}", p.no_extrusion as u8).unwrap()
        }
    }
    for (i, r) in chain_extrusion_entities(&entities, start, false, s) {
        write!(out, " {i:x}{}", r as u8).unwrap()
    }
    chain_and_reorder_extrusion_entities(&mut entities, start, true, s);
    for e in entities {
        write!(out, " {:x}{}{}", e.role() as u8, e.can_reverse() as u8, matches!(e, ExtrusionEntity::Loop(_)) as u8)
            .unwrap();
        for p in e.as_polyline().unwrap().points {
            write!(out, " {:x} {:x}", p.x, p.y).unwrap()
        }
        let (a, b) = e.endpoints().unwrap();
        write!(out, " {:x} {:x} {:x}", a.x, b.y, e.total_volume(s).to_bits()).unwrap()
    }
    out
}
fn main() {
    for line in io::stdin().lines() {
        println!("{}", replay(&line.unwrap()))
    }
}
#[test]
fn fixtures() {
    let mut answers = include_str!("../tests/answers.txt").lines();
    for line in include_str!("../tests/requests.txt").lines() {
        assert_eq!(replay(line), answers.next().unwrap())
    }
    assert_eq!(answers.next(), None);
}
