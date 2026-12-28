use orca_seams::{
    Candidate, Mode, Paint, Perimeter,
    contour::{Contour, Resolver},
};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(line: &str) -> String {
    let mut input = line.split_ascii_whitespace();
    macro_rules! read {
        ($t:ty) => {
            input.next().unwrap().parse::<$t>().unwrap()
        };
    }
    if line.starts_with("-1 ") {
        input.next();
        return walls(read!(f64), read!(f64), read!(u8), read!(u8));
    }
    let mode = [Mode::Nearest, Mode::Aligned, Mode::AlignedBack, Mode::Rear, Mode::Random][read!(usize)];
    let vertex = read!(usize);
    let direction = read!(isize);
    let radius = read!(f64);
    let flags = read!(u8);
    let mut points = Vec::new();
    let mut layers = Vec::new();
    let source = usize::from(direction < 0);
    for l in 0..2 {
        let mut layer = Vec::new();
        for i in 0..read!(usize) {
            let mut c = Contour {
                hole: read!(u8) != 0,
                reliable: read!(u8) != 0,
                width: read!(f64),
                nozzle: read!(f64),
                points: vec![],
            };
            for _ in 0..read!(usize) {
                let x = read!(f64);
                let y = read!(f64);
                c.points.push([x, y]);
                if l == source && i == 0 {
                    points.push(Candidate {
                        position: [x as f32, y as f32, 0.2],
                        angle: read!(f32),
                        visibility: read!(f32),
                        overhang: read!(f32),
                        embedded: read!(f32),
                        paint: [Paint::Blocked, Paint::Neutral, Paint::Enforced][read!(usize)],
                        central: read!(u8) != 0,
                    });
                }
            }
            layer.push(c)
        }
        layers.push(layer)
    }
    assert!(input.next().is_none());
    let wall = Perimeter {
        points: &points,
        width: layers[source][0].width as f32,
        exact_enforced_ends: flags & 1 != 0,
        exact_blocked_ends: flags & 2 != 0,
    };
    let result = Resolver::new(layers, Default::default()).resolve(source, 0, vertex, direction, radius);
    let mut out = format!(
        "{} {} {}",
        match result.contours.len() {
            1 => 0,
            0 => 1,
            _ => 2,
        },
        u8::from(!result.by_bounds),
        u8::from(result.uncertain)
    );
    for i in result.contours {
        write!(out, " {i}").unwrap()
    }
    let (index, p) = wall.pick(mode, [3., -2.]).unwrap();
    write!(
        out,
        " | {index} {} {} {}",
        p[0].to_bits(),
        p[1].to_bits(),
        wall.corner_influence(vertex, 0.4, 0.8).to_bits()
    )
    .unwrap();
    let q = wall.place_on_loop(vertex, [3., -2.]);
    write!(out, " {} {}", q[0].to_bits(), q[1].to_bits()).unwrap();
    let w = points[1].position[0];
    let h = points[2].position[1];
    let samples = orca_seams::visibility::sample(
        &[[0., 0., 0.], [w, 0., 0.], [w, h, 0.], [0., h, 0.], [0., h, 1.], [w, h, 1.]],
        &[[0, 1, 2], [0, 2, 3], [3, 2, 5], [3, 5, 4]],
        if flags & 1 != 0 { 2 } else { 4 },
        mode,
        8,
    )
    .unwrap();
    for s in samples.samples {
        let [x, y, z] = s.position.map(f32::to_bits);
        write!(out, " {} {x} {y} {z} {}", s.face, s.visibility.to_bits()).unwrap();
    }
    out
}
fn main() {
    for line in io::stdin().lock().lines() {
        println!("{}", replay(&line.unwrap()))
    }
}
#[test]
fn reference() {
    for pair in include_str!("../tests/seams.txt").lines().collect::<Vec<_>>().chunks(2) {
        assert_eq!(replay(pair[0]), pair[1], "{}", pair[0]);
    }
}

fn walls(w: f64, h: f64, inset: u8, flags: u8) -> String {
    use orca_config::{
        DynamicConfig, SubstitutionContext, SubstitutionRule, defs,
        static_config::{FullPrintConfig, StaticConfig},
    };
    use orca_geometry::{ExPolygon, Point, Polygon, Scale, Transformation};
    use orca_mesh::its_make_cube;
    use orca_model::{Model, ModelVolumeType};
    use orca_seams::{precise, wall};
    use orca_slicer::print::Print;
    let mut model = Model::default();
    for n in 0..=flags & 1 {
        let obj = model.add_object();
        let part = obj.add_volume(its_make_cube(w + f64::from(n), h, 0.6), ModelVolumeType::ModelPart);
        if flags & 2 != 0 {
            part.seam_facets.set_triangle_from_string(5, "4");
            part.seam_facets.set_triangle_from_string(8, "8");
        }
        if inset != 0 {
            let cut = obj.add_volume(its_make_cube(4., 4., 2.), ModelVolumeType::NegativeVolume);
            cut.transform.set_offset([if inset == 2 { w } else { w / 2. }, h / 2., 0.3]);
        }
        for k in 0..=(flags >> 2) & 1 {
            let mut t = Transformation::default();
            t.set_offset([50. * f64::from(n) + 10., 50. * f64::from(k) + 10., 0.]);
            obj.add_instance(t);
        }
    }
    let mut print = Print::default();
    let mut config = DynamicConfig::new(&defs::PRINT_CONFIG);
    for key in FullPrintConfig::keys() {
        config.insert(key, defs::PRINT_CONFIG.get(key).unwrap().default_option());
    }
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Disable);
    for (key, value) in [
        ("spiral_mode", if flags & 8 != 0 { "1" } else { "0" }),
        ("wall_loops", if flags & 8 != 0 { "1" } else { "3" }),
        ("wall_generator", if flags & 16 != 0 { "arachne" } else { "classic" }),
    ] {
        config.set_deserialize(key, value, &mut ctx).unwrap();
    }
    print.apply(model, config).unwrap();
    let mut out = String::from("W");
    for o in &mut print.objects {
        o.slice(&print.settings).unwrap();
        o.make_perimeters(&print.settings, 1000).unwrap();
        for layer in &o.layers {
            use orca_geometry::Line;
            use orca_seams::travel::{Boundary, InternalIslands};
            use orca_toolpath::FlowRole;
            let scale = print.settings.scale;
            let islands = InternalIslands::new(layer, scale);
            let spacing = o.flow(&print.settings, layer, 0, FlowRole::Perimeter).unwrap().scaled_spacing(scale) as f32;
            let inside = orca_seams::travel::internal(layer, spacing, scale).unwrap();
            for contours in [layer.lslices.as_slice(), inside.as_slice()] {
                let bounds = Boundary::new(
                    contours.iter().flat_map(|e| e.contours().cloned()).collect(),
                    &[Point::new(-16000000, -16000000), Point::new(16000000, 16000000)],
                    scale,
                )
                .unwrap();
                for j in 0..4 {
                    let a = Point::new(
                        -(w as i64) * 500000 + 170231 + j * 702113,
                        (i64::from(flags) * 712387 + j * 1098373) % 8000000 - 4000000,
                    );
                    let b = Point::new(
                        w as i64 * 500000 - 81327 - j * 713233,
                        (h as i64 * 709931 + j * 729331) % 8000000 - 4000000,
                    );
                    let (count, path) = bounds.route(Line::new(a, b), spacing);
                    write!(
                        out,
                        " T{count} {} {}",
                        u8::from(islands.contains(&orca_geometry::Polyline::new(vec![a, b]))),
                        u8::from(islands.contains(&path))
                    )
                    .unwrap();
                    for p in path.points {
                        write!(out, " {} {}", p.x, p.y).unwrap()
                    }
                }
            }
            let walls = wall::extract(layer, flags & 32 != 0);
            write!(out, " L{}", walls.len()).unwrap();
            for w in walls {
                let mut poly = w.polygon;
                write!(out, " {} {}", w.hole.map_or(-1, i32::from), poly.points.len()).unwrap();
                for p in &poly.points {
                    write!(out, " {} {}", p.x, p.y).unwrap()
                }
                if poly.points.is_empty() {
                    continue;
                }
                for p in wall::candidates(poly.clone(), layer.slice_z as f32, 0.4, Scale::Standard) {
                    write!(out, " {}", p.angle.to_bits()).unwrap()
                }
                poly.set_counter_clockwise(true);
                let region = ExPolygon {
                    contour: Polygon::new(vec![
                        Point::new(-2000000, -30000000),
                        Point::new(2500000, -30000000),
                        Point::new(2500000, 30000000),
                        Point::new(-2000000, 30000000),
                    ]),
                    holes: vec![],
                };
                let e = precise::extract(&poly, &[region]);
                write!(out, " S{}{} {}", u8::from(e.valid), u8::from(e.full), e.discarded).unwrap();
                for (a, b) in e.segments() {
                    write!(out, " {} {} {} {}", a.x, a.y, b.x, b.y).unwrap()
                }
            }
        }
    }
    out
}
