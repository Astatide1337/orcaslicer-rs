use orca_config::static_config::PrintConfig;
use orca_gcode::*;
use orca_toolpath::ExtrusionRole;
use std::{fmt::Write, io::Read};

fn replay(mode: &str, flags: u32, input: &str) -> String {
    let mut out = String::new();
    let c = PrintConfig {
        use_relative_e_distances: flags & 1 != 0,
        spiral_mode_smooth: flags & 2 != 0,
        high_precision_gcode: flags & 4 != 0,
        ..Default::default()
    };
    match mode {
        "geometry" => return geometry(input),
        "cooling" => {
            let c = PrintConfig {
                slow_down_for_layer_cooling: vec![1],
                slow_down_layer_time: vec![30.],
                slow_down_min_speed: vec![10.],
                fan_min_speed: vec![15.],
                fan_max_speed: vec![85.],
                auxiliary_fan: flags & 2 != 0,
                filament_diameter: vec![1.75, 1.75],
                ..c
            };
            let w = GCodeWriter::new(c, vec![0, 1]);
            let mut cb = CoolingBuffer::new(&w, vec![0, 1]);
            for (i, layer) in layers(input).enumerate() {
                out += &cb.process_layer(layer, i, true, &[]);
            }
        }
        "pressure" => {
            let c = PrintConfig {
                max_volumetric_extrusion_rate_slope: 2.5,
                max_volumetric_extrusion_rate_slope_segment_length: 2.,
                extrusion_rate_smoothing_external_perimeter_only: flags & 2 != 0,
                filament_diameter: vec![1.75; 1101],
                ..c
            };
            let mut pe = PressureEqualizer::new(&c);
            for layer in layers(input) {
                match pe.process_layer(Some(layer)) {
                    Ok(Some(s)) => out += &s,
                    Ok(None) => (),
                    Err(e) => {
                        writeln!(out, "ERROR {e}").unwrap();
                        return out;
                    }
                }
            }
            if let Some(s) = pe.process_layer(None).unwrap() {
                out += &s;
            }
        }
        "fan" => {
            let w = GCodeWriter::new(c, vec![0]);
            return FanMover::new(
                &w,
                if flags & 2 != 0 { 0.8 } else { 0. },
                flags & 1 != 0,
                false,
                if flags & 4 != 0 { 0.2 } else { 0. },
            )
            .process_gcode(input, true);
        }
        "adaptive" => {
            let c = PrintConfig {
                gcode_flavor: orca_config::enums::GCodeFlavor::Klipper,
                gcode_comments: flags & 1 != 0,
                enable_pressure_advance: vec![1, 1, 0],
                adaptive_pressure_advance: vec![1, 0, 1],
                adaptive_pressure_advance_model: vec!["0.1,1,1000\n0.05,10,1000\n0.07,2,3000\n0.15,12,3000".into()],
                adaptive_pressure_advance_bridges: vec![0.02],
                ..c
            };
            let w = GCodeWriter::new(c, vec![0]);
            return AdaptivePAProcessor::default().process_layer(&w, input.to_owned());
        }
        "reader" => {
            GCodeReader::new(&c).parse_buffer(input, |r, l| {
                write!(out, "{} {} ", l.cmd(), l.has_unknown_axis() as u8).unwrap();
                for a in AXES {
                    if l.has(a) {
                        write!(out, "{}={:x} ", a as usize, l.precise_value(a).to_bits()).unwrap();
                    }
                }
                for v in [l.dist_xy(r), l.dist(r, Axis::Z), l.dist(r, Axis::E)] {
                    write!(out, "{:x} ", v.to_bits()).unwrap();
                }
                writeln!(out, "{}{}{}", l.travel() as u8, l.extruding(r) as u8, l.retracting(r) as u8).unwrap();
            });
        }
        "spiral" => {
            let mut vase = SpiralVase::new(&c);
            vase.max_xy_smoothing = 0.8;
            let mut start = 0;
            let mut idx = 0;
            while start < input.len() {
                let end =
                    input.match_indices(";LAYER_CHANGE").map(|(i, _)| i).find(|&i| i > start).unwrap_or(input.len());
                vase.enable(idx > 0);
                idx += 1;
                out += &vase.process_layer(&input[start..end], end == input.len());
                start = end;
            }
        }
        "pa" => {
            let comp =
                SmallAreaInfillFlowCompensator::new(&["0,0.1", "1,0.3", "2,0.9", "3,1"].map(String::from)).unwrap();
            let mut pa = AdaptivePAInterpolator::default();
            let mut lines = input.lines();
            while let Some(n) = lines.next() {
                let mut model = String::new();
                for line in lines.by_ref().take(n.parse().unwrap()) {
                    writeln!(model, "{line}").unwrap();
                }
                let status = pa.parse_and_set_data(&model);
                let mut args = lines.next().unwrap().split_whitespace().map(|s| s.parse().unwrap());
                let (x, y) = (args.next().unwrap(), args.next().unwrap());
                writeln!(
                    out,
                    "{status} {:x} {:x} P",
                    pa.interpolate(x, y).to_bits(),
                    comp.modify_flow(x, y, ExtrusionRole::SolidInfill).to_bits()
                )
                .unwrap();
            }
        }
        _ => panic!(),
    }
    out
}
fn main() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let args: Vec<_> = std::env::args().collect();
    print!("{}", replay(&args[1], args[2].parse().unwrap(), &input));
}
#[test]
fn filters() {
    assert_eq!(
        geometry(include_str!("../../../oracle/gcode/geometry.txt")),
        include_str!("../../../oracle/gcode/geometry.out")
    );
    assert_eq!(
        replay("cooling", 3, include_str!("../../../oracle/gcode/speed.txt")),
        include_str!("../../../oracle/gcode/cooling.txt")
    );
    assert_eq!(
        replay("pressure", 1, include_str!("../../../oracle/gcode/speed.txt")),
        include_str!("../../../oracle/gcode/pressure.txt")
    );
    let tagged = include_str!("../../../oracle/gcode/tagged.txt");
    assert_eq!(replay("fan", 7, tagged), include_str!("../../../oracle/gcode/fan.txt"));
    assert_eq!(replay("adaptive", 1, tagged), include_str!("../../../oracle/gcode/adaptive.txt"));
    let s = include_str!("../../../oracle/gcode/layers.txt");
    assert_eq!(replay("reader", 1, s), include_str!("../../../oracle/gcode/reader.txt"));
    assert_eq!(replay("spiral", 7, s), include_str!("../../../oracle/gcode/spiral.txt"));
    assert_eq!(
        replay("pa", 0, include_str!("../../../oracle/gcode/pa.txt")),
        include_str!("../../../oracle/gcode/pa.out")
    );
}
fn layers(input: &str) -> impl Iterator<Item = &str> {
    let mut prev = 0;
    input.match_indices(";LAYER_CHANGE").map(|(i, _)| i).filter(|&i| i != 0).chain([input.len()]).map(move |end| {
        let s = &input[prev..end];
        prev = end;
        s
    })
}
fn geometry(input: &str) -> String {
    use orca_gcode::extents::{Extents, InternalRegions};
    use orca_geometry::{ExPolygon, Point, Polygon, Polyline, Polyline3, Scale, Surface};
    use orca_toolpath::{ExtrusionEntity, ExtrusionPath};
    let contour = Polygon::new(vec![
        Point::new(0, 0),
        Point::new(10000000, 0),
        Point::new(10000000, 10000000),
        Point::new(0, 10000000),
    ]);
    let surface = Surface { expolygon: ExPolygon { contour, holes: Vec::new() }, ..Default::default() };
    let regions = InternalRegions::new([&surface]);
    let mut out = String::new();
    for line in input.lines() {
        let mut fields = line.splitn(8, ' ');
        let [x, y, u, v] = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
        let [width, length, temp] = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
        let l = GCodeLine::parse(fields.next().unwrap());
        let path = Polyline::new(vec![Point::new(x, y), Point::new(u, v)]);
        let e = ExtrusionEntity::Path(ExtrusionPath::new(
            Polyline3::from_polyline(&path, 0),
            ExtrusionRole::Perimeter,
            1.,
            width,
            0.2,
        ));
        let b = Extents::extrusions(&[e], Scale::Standard);
        for a in b.min.into_iter().chain(b.max) {
            write!(out, "{:x} ", a.to_bits()).unwrap();
        }
        for m in ["Elegoo Centauri", "Elegoo Centauri Carbon 2"] {
            let t = elegoo::estimate_m6211_time(&l, m, length, temp, [x as f64 * 1e-6, y as f64 * 1e-6]);
            write!(out, "{:x} ", t.to_bits()).unwrap();
        }
        writeln!(out, "{}", regions.travel_inside_internal_regions(&path, Scale::Standard) as u8).unwrap();
    }
    out
}
