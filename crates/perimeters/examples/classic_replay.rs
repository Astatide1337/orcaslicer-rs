use orca_config::{enums::*, static_config::*};
use orca_geometry::*;
use orca_perimeters::*;
use orca_toolpath::*;
use std::{fmt::Write, io};
fn emit_path(s: &mut String, p: &ExtrusionPath) {
    write!(
        s,
        " {} {} {} {} {}",
        p.role as u8,
        p.width.to_bits(),
        p.height.to_bits(),
        p.mm3_per_mm.to_bits(),
        p.polyline.points.len()
    )
    .unwrap();
    for q in &p.polyline.points {
        write!(s, " {} {}", q.x, q.y).unwrap()
    }
}
fn emit(s: &mut String, c: &ExtrusionEntityCollection) {
    write!(s, " C {}", c.entities.len()).unwrap();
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
            _ => panic!(),
        }
    }
}
fn replay(line: &str) -> String {
    let mut it = line.split_whitespace();
    macro_rules! read {
        () => {
            it.next().unwrap().parse().unwrap()
        };
    }
    let layer = read!();
    let mut region = PrintRegionConfig {
        wall_loops: read!(),
        wall_sequence: WallSequence::from_i32(read!()).unwrap(),
        wall_direction: WallDirection::from_i32(read!()).unwrap(),
        precise_outer_wall: it.next() == Some("1"),
        detect_thin_wall: it.next() == Some("1"),
        gap_infill_speed: vec![read!()],
        detect_overhang_wall: false,
        overhang_reverse: false,
        top_bottom_infill_wall_overlap: 17.,
        top_shell_layers: 3,
        bottom_shell_layers: 3,
        filter_out_gap_fill: 0.15,
        ..Default::default()
    };
    let one: i32 = read!();
    region.only_one_wall_top = one == 1;
    region.only_one_wall_first_layer = one == 2;
    let outer = Flow::new(read!(), 0.2, 0.4).unwrap();
    let inner = Flow::new(read!(), 0.2, 0.4).unwrap();
    let mut rings = (0..read!()).map(|_| Polygon::new((0..read!()).map(|_| Point::new(read!(), read!())).collect()));
    let expolygon = ExPolygon { contour: rings.next().unwrap(), holes: rings.collect() };
    region.detect_overhang_wall = it.next() == Some("1");
    region.overhang_reverse = it.next() == Some("1");
    region.overhang_reverse_internal_only = it.next() == Some("1");
    region.unsupported_wall_last = it.next() == Some("1");
    region.overhang_reverse_threshold = orca_config::FloatOrPercent::new(50., true);
    let mut lower = expolygon.clone();
    lower.translate(Point::new(read!(), read!()));
    let g = PerimeterGenerator {
        lower: Some(&[lower]),
        overhang: Flow::bridging_flow(0.4, 0.4),
        slices: &[Surface { expolygon, ..Default::default() }],
        layer,
        layer_height: 0.2,
        scale: Scale::Standard,
        outer,
        inner,
        solid: inner,
        region: &region,
        object: &PrintObjectConfig { brim_width: 0., ..Default::default() },
        print: &PrintConfig { resolution: 0.012, nozzle_diameter: vec![0.4], ..Default::default() },
        spiral: false,
    };
    let out = g.process_classic().unwrap();
    let mut s = String::new();
    emit(&mut s, &out.loops);
    emit(&mut s, &out.gaps);
    for polys in [out.fill.surfaces.paths().collect::<Vec<_>>(), out.no_overlap.paths().collect()] {
        write!(s, " R {}", polys.len()).unwrap();
        for p in polys {
            write!(s, " {}", p.len()).unwrap();
            for q in p {
                write!(s, " {} {}", q.x, q.y).unwrap()
            }
        }
    }
    s
}
fn main() {
    for line in io::stdin().lines() {
        println!("{}", replay(&line.unwrap()))
    }
}
#[test]
fn reference() {
    for line in include_str!("../../../oracle/perimeters/classic.tsv").lines() {
        let (input, out) = line.split_once('\t').unwrap();
        assert_eq!(replay(input), out);
    }
}
