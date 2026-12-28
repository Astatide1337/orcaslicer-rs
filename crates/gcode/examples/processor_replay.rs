use orca_config::{
    enums::{ConfigEnum, GCodeFlavor},
    static_config::PrintConfig,
};
use orca_gcode::processor::GCodeProcessor;
use std::fmt::Write;
fn replay(input: &str, flavor: i32, bbl: bool, multi: bool, elegoo: bool) -> String {
    let mut c = PrintConfig {
        temperature_vitrification: vec![30],
        nozzle_hrc: 15,
        required_nozzle_HRC: vec![35],
        gcode_flavor: GCodeFlavor::from_i32(flavor).unwrap(),
        machine_max_junction_deviation: vec![0.017],
        ..Default::default()
    };
    if elegoo {
        c.printer_model = "Elegoo Centauri Carbon 2".into();
    }
    if multi {
        c.filament_diameter = vec![1.75, 1.75];
        c.filament_map = vec![1, 1];
    }
    let mut p = GCodeProcessor::with_printer(c.clone(), bbl);
    p.process_buffer(input);
    let r = p.finalize();
    if std::env::args().nth(1).as_deref() == Some("bench") {
        return format!("{:x} {:x} ", r.moves.len(), r.times[0].to_bits());
    }
    use orca_geometry::{BoundingBox, Point, Scale};
    let l = r.check_multi_extruder_gcode_valid(
        &c,
        &orca_gcode::processor::PrintLimits {
            extruders: 2,
            plate: &[[0., 0.], [120., 0.], [120., 120.], [0., 120.]],
            height: 3.,
            offset: [0.; 2],
            exclusions: &[vec![BoundingBox::new(Point::default(), Point::new(200000000, 200000000)).polygon()], vec![]],
            heights: &[1., 2.],
            filament_map: &[1, 2],
            forbidden: &[vec![1], vec![0]],
            scale: Scale::Standard,
        },
    );
    let mut out = format!("{:x} ", l.error_code);
    for m in l.limit_filament_maps {
        write!(out, "{m:x} ").unwrap();
    }
    for map in [l.area, l.height] {
        for (e, pairs) in map {
            for (f, o) in pairs {
                write!(out, "{e:x} {f:x} {o:x} ").unwrap();
            }
        }
        out.push_str("L\n");
    }
    out + &dump(r)
}
fn dump(r: orca_gcode::processor::ProcessorResult) -> String {
    let mut s = String::new();
    if !r.lines_ends.is_empty() {
        for n in r.lines_ends {
            write!(s, "{n:x} ").unwrap();
        }
        s.push_str("E\n");
    }
    for v in r.moves {
        write!(s, "{:x} {:x} {:x} {:x} {:x} ", v.gcode_id, v.kind as u8, v.role as u8, v.tool, v.color).unwrap();
        for x in [
            v.position[0],
            v.position[1],
            v.position[2],
            v.delta_e,
            v.feedrate,
            v.actual_feedrate,
            v.width,
            v.height,
            v.mm3_per_mm,
            v.travel_dist,
            v.fan_speed,
            v.temperature,
            v.pressure_advance,
            v.acceleration,
            v.jerk,
            v.time[0],
            v.time[1],
            v.layer_duration,
        ] {
            write!(s, "{:x} ", x.to_bits()).unwrap();
        }
        writeln!(
            s,
            "{:x} {:x} {:x} {:x} M",
            v.layer_id,
            v.internal_only as u8,
            v.object_label_id.unwrap_or(-1),
            v.print_z.to_bits()
        )
        .unwrap();
    }
    for (t, a) in r.times.into_iter().zip(r.prepare) {
        write!(s, "{:x} {:x} ", t.to_bits(), a.to_bits()).unwrap();
    }
    writeln!(s, "{:x} {:x} T", r.initial_layer_time.to_bits(), r.filament.usage.travel_distance.to_bits()).unwrap();
    for (i, v) in &r.filament.usage.total {
        write!(s, "{i:x} {:x} ", v.to_bits()).unwrap();
    }
    s.push_str("V\n");
    let u = &r.filament.usage;
    for map in [&u.model, &u.prime_tower, &u.support, &u.flush] {
        for (i, v) in map {
            write!(s, "{i:x} {:x} ", v.to_bits()).unwrap();
        }
        s.push_str("F\n");
    }
    for x in r.filament.by_color {
        write!(s, "{:x} ", x.to_bits()).unwrap();
    }
    s.push_str("C\n");
    for (role, (a, b)) in r.filament.by_role {
        write!(s, "{role:x} {:x} {:x} ", a.to_bits(), b.to_bits()).unwrap();
    }
    s.push_str("R\n");
    for x in [
        u.filament_changes,
        r.flush_changes,
        r.extruder_changes,
        r.load_time.to_bits(),
        r.unload_time.to_bits(),
        r.change_time.to_bits(),
        r.travel_moves,
        r.seam_gap.to_bits(),
        r.seam_scarf.to_bits(),
    ] {
        write!(s, "{x:x} ").unwrap();
    }
    s.push_str("S\n");
    for m in r.plate_mass.layers {
        for v in [m.mass, m.volume].into_iter().chain(m.moment).chain(m.second).chain(m.cross) {
            write!(s, "{:x} ", v.to_bits()).unwrap();
        }
        s.push_str("L\n");
    }
    if let Some(e) = r.plate_mass.extent {
        for v in e.into_iter().flatten() {
            write!(s, "{:x} ", v.to_bits()).unwrap();
        }
        s.push_str("B\n");
    }
    for w in r.warnings {
        write!(s, "{} {} {}", w.level, w.message, w.code).unwrap();
        for p in w.params {
            write!(s, " {p}").unwrap();
        }
        s.push('\n');
    }
    s
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("file") {
        print!(
            "{}",
            dump(GCodeProcessor::process_file(std::path::Path::new(&std::env::args().nth(2).unwrap())).unwrap())
        );
        return;
    }
    print!(
        "{}",
        replay(
            &std::io::read_to_string(std::io::stdin()).unwrap(),
            std::env::args().nth(1).unwrap().parse().unwrap_or(0),
            std::env::args().len() > 2,
            std::env::args().len() > 3,
            std::env::args().len() > 4
        )
    );
}
#[test]
fn processor() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/motion.txt"), 1, false, false, false),
        include_str!("../../../oracle/gcode/motion.out")
    );
}
#[test]
fn virtual_moves_and_elegoo() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/virtual.txt"), 1, false, false, false),
        include_str!("../../../oracle/gcode/virtual.out")
    );
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/elegoo.txt"), 1, true, true, true),
        include_str!("../../../oracle/gcode/elegoo.out")
    );
}
