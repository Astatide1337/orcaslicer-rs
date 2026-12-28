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
            ExtrusionEntity::MultiPath { inset_idx, paths, .. } => {
                write!(s, " M {} {}", inset_idx, paths.len()).unwrap();
                for p in paths {
                    emit_path(s, p)
                }
            }
        }
    }
}
#[derive(Default)]
struct Replay {
    region: PrintRegionConfig,
    object: PrintObjectConfig,
    print: PrintConfig,
}
impl Replay {
    fn replay(&mut self, line: &str, arachne: bool) -> String {
        let mut it = line.split_whitespace();
        macro_rules! read {
            () => {
                it.next().unwrap().parse().unwrap()
            };
        }
        let layer = read!();
        let region = &mut self.region;
        region.wall_loops = read!();
        region.wall_sequence = WallSequence::from_i32(read!()).unwrap();
        region.wall_direction = WallDirection::from_i32(read!()).unwrap();
        region.precise_outer_wall = it.next() == Some("1");
        region.detect_thin_wall = it.next() == Some("1");
        region.gap_infill_speed = vec![read!()];
        region.top_bottom_infill_wall_overlap = 17.;
        region.top_shell_layers = 3;
        region.bottom_shell_layers = 3;
        region.filter_out_gap_fill = 0.15;
        self.object.brim_width = 0.;
        self.print.resolution = 0.012;
        self.print.nozzle_diameter = vec![0.4];
        let one: i32 = read!();
        region.only_one_wall_top = one == 1;
        region.only_one_wall_first_layer = one == 2;
        let outer = Flow::new(read!(), 0.2, 0.4).unwrap();
        let inner = Flow::new(read!(), 0.2, 0.4).unwrap();
        let mut rings =
            (0..read!()).map(|_| Polygon::new((0..read!()).map(|_| Point::new(read!(), read!())).collect()));
        let expolygon = ExPolygon { contour: rings.next().unwrap(), holes: rings.collect() };
        region.detect_overhang_wall = it.next() == Some("1");
        region.overhang_reverse = it.next() == Some("1");
        region.overhang_reverse_internal_only = it.next() == Some("1");
        region.unsupported_wall_last = it.next() == Some("1");
        region.overhang_reverse_threshold = orca_config::FloatOrPercent::new(50., true);
        let mut lower = expolygon.clone();
        region.extra_perimeters_on_overhangs = it.next() == Some("1");
        let delta = Point::new(read!(), read!());
        lower.translate(delta);
        region.counterbore_hole_bridging = CounterboreHoleBridgingOption::from_i32(read!()).unwrap();
        if region.counterbore_hole_bridging != CounterboreHoleBridgingOption::None && !expolygon.holes.is_empty() {
            lower = expolygon.clone();
            let c = lower.extents().center();
            for p in &mut lower.holes[0].points {
                let d = *p - c;
                p.x += d.x / 2;
                p.y += d.y / 2
            }
        }
        let mut upper = expolygon.clone();
        upper.translate(Point::new(-delta.x / 2, -delta.y / 2));
        let has_top = it.next() == Some("1");
        region.top_surface_expansion = it.next().map_or(0., |v| v.parse().unwrap());
        region.top_surface_density = 100.;
        region.infill_wall_overlap = 11.;
        let g = PerimeterGenerator {
            lower: Some(&[lower]),
            upper: has_top.then_some(std::slice::from_ref(&upper)),
            upper_same_region: None,
            overhang: Flow::bridging_flow(0.4, 0.4),
            slices: &[Surface { expolygon, ..Default::default() }],
            layer,
            layer_height: 0.2,
            model_rotation_rad: 0.,
            scale: Scale::Standard,
            outer,
            inner,
            solid: inner,
            region,
            object: &self.object,
            print: &self.print,
            spiral: false,
        };
        let out = if arachne { g.process_arachne() } else { g.process_classic() }.unwrap();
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
}
fn main() {
    let mut context = Replay::default();
    let arachne = std::env::args().len() > 1;
    for line in io::stdin().lines() {
        println!("{}", context.replay(&line.unwrap(), arachne))
    }
}
#[test]
fn reference() {
    for line in include_str!("../../../oracle/perimeters/classic.tsv").lines() {
        let (input, out) = line.split_once('\t').unwrap();
        assert_eq!(Replay::default().replay(input, false), out);
    }
}
#[test]
fn arachne_reference() {
    for line in include_str!("../../../oracle/perimeters/arachne.tsv").lines() {
        let (input, out) = line.split_once('\t').unwrap();
        assert_eq!(Replay::default().replay(input, true), out);
    }
}
