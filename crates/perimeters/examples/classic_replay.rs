use orca_config::{enums::*, static_config::*};
use orca_geometry::*;
use orca_perimeters::*;
use orca_toolpath::*;
use std::{fmt::Write, io};
fn emit_path(s: &mut String, p: &ExtrusionPath) {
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
        write!(s, " {} {}", q.x, q.y).unwrap()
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
#[derive(Default)]
struct Replay {
    region: PrintRegionConfig,
    object: PrintObjectConfig,
    print: PrintConfig,
    rng: Option<std::cell::RefCell<orca_config::placeholder::Mt19937>>,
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
        let n: i32 = read!();
        let (mut spiral, mut extra_perimeters) = (false, 0);
        if n < 0 {
            spiral = it.next() == Some("1");
            extra_perimeters = read!();
            region.alternate_extra_wall = it.next() == Some("1");
            self.object.brim_type = BrimType::OuterOnly;
            self.object.brim_width = read!();
            self.object.raft_layers = read!();
            region.sparse_infill_density = read!();
            region.bridge_angle = read!();
            region.align_infill_direction_to_model = it.next() == Some("1");
            region.top_shell_layers = read!();
            region.bottom_shell_layers = read!();
        }
        let mut rings =
            (0..n.abs()).map(|_| Polygon::new((0..read!()).map(|_| Point::new(read!(), read!())).collect()));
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
        let mut compatible = vec![];
        let (other, a, b);
        let fuzzy = if let Some(kind) = it.next() {
            region.fuzzy_skin = FuzzySkinType::from_i32(kind.parse().unwrap()).unwrap();
            region.fuzzy_skin_noise_type = NoiseType::from_i32(read!()).unwrap();
            region.fuzzy_skin_first_layer = true;
            region.fuzzy_skin_mode = FuzzySkinMode::from_i32(layer % 3).unwrap();
            region.fuzzy_skin_thickness = 0.12;
            region.fuzzy_skin_point_distance = 0.5;
            let split: i32 = read!();
            let mut second = region.clone();
            match split {
                1 => second.fuzzy_skin = FuzzySkinType::None,
                2 => second.fuzzy_skin_thickness = 0.07,
                3 => second.fuzzy_skin = FuzzySkinType::All,
                _ => {}
            }
            other = second;
            let mut left = expolygon.extents();
            let mut right = left;
            left.max.x = left.center().x;
            right.min.x = left.max.x;
            let surface = |bounds: BoundingBox| {
                [Surface { expolygon: ExPolygon { contour: bounds.polygon(), holes: vec![] }, ..Default::default() }]
            };
            a = surface(left);
            b = surface(right);
            compatible.push((&*region, a.as_slice()));
            if split > 0 {
                compatible.push((&other, b.as_slice()))
            }
            Some(fuzzy::FuzzyInput {
                slice_z: 0.1,
                compatible_regions: &compatible,
                rng: self
                    .rng
                    .get_or_insert_with(|| std::cell::RefCell::new(orca_config::placeholder::Mt19937::new(42))),
            })
        } else {
            None
        };
        let g = PerimeterGenerator {
            lower: (fuzzy.is_none() || layer > 0).then_some(std::slice::from_ref(&lower)),
            fuzzy,
            upper: has_top.then_some(std::slice::from_ref(&upper)),
            upper_same_region: None,
            overhang: Flow::bridging_flow(0.4, 0.4),
            slices: &[Surface { expolygon, extra_perimeters, ..Default::default() }],
            layer,
            layer_height: 0.2,
            model_rotation_rad: 0.3,
            scale: Scale::Standard,
            outer,
            inner,
            solid: inner,
            region,
            object: &self.object,
            print: &self.print,
            spiral,
        };
        let out = if arachne { g.process_arachne() } else { g.process_classic() }.unwrap();
        let mut s = String::new();
        emit(&mut s, &out.loops);
        emit(&mut s, &out.gaps);
        write!(s, " S {}", out.fill.surfaces.len()).unwrap();
        for surface in &out.fill.surfaces {
            write!(
                s,
                " {} {} {:x} {:x} {}",
                surface.surface_type as u8,
                surface.extra_perimeters,
                surface.bridge_angle.to_bits(),
                surface.thickness.to_bits(),
                surface.thickness_layers
            )
            .unwrap();
        }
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
    let arachne = std::env::args().nth(1).as_deref() == Some("arachne");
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

#[test]
fn painted() {
    for arachne in [false, true] {
        let mut context = Replay::default();
        for line in include_str!("../../../oracle/perimeters/painted.tsv").lines() {
            let mut fields = line.split('\t');
            let input = fields.next().unwrap();
            assert_eq!(context.replay(input, arachne), fields.nth(usize::from(arachne)).unwrap());
        }
    }
}
