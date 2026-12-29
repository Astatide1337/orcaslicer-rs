use orca_config::{
    enums::{ConfigEnum, GCodeFlavor},
    static_config::PrintConfig,
};
use orca_gcode::processor::GCodeProcessor;
use std::fmt::Write;
fn replay(input: &str, flavor: i32, bbl: bool, multi: bool, mode: &str) -> String {
    let mut c = PrintConfig {
        temperature_vitrification: vec![30],
        nozzle_hrc: 15,
        required_nozzle_HRC: vec![35],
        gcode_flavor: GCodeFlavor::from_i32(flavor).unwrap(),
        machine_max_junction_deviation: vec![0.017],
        ..Default::default()
    };
    if mode == "elegoo" {
        c.printer_model = "Elegoo Centauri Carbon 2".into();
    }
    if multi {
        c.filament_diameter = vec![1.75, 1.75];
        c.filament_map = vec![1, 1];
    }
    if mode == "rack" {
        c.extruder_type = vec![0, 0];
        c.printer_extruder_variant = vec!["Direct Drive Standard".into(); 2];
        c.printer_extruder_id = vec![1, 2];
        c.machine_max_speed_x = vec![300., 200., 16., 12.];
        c.machine_max_acceleration_x = vec![500., 300., 90., 60.];
        c.nozzle_diameter = vec![0.4, 0.4];
        c.nozzle_volume = vec![70., 80.];
        c.filament_map = vec![1, 2];
        c.machine_load_filament_time = 12.3;
        c.machine_unload_filament_time = 7.8;
        c.machine_tool_change_time = 1.2;
        c.extruder_max_nozzle_count = vec![1, 2];
        c.extruder_offset = vec![[0., 0.]; 2];
    }
    let bench = std::env::args().nth(1).as_deref() == Some("bench");
    c.bed_exclude_volumes = "0.1..3;10x10,150x10,150x150,10x150".into();
    let mut p = GCodeProcessor::with_printer(c.clone(), bbl);
    if mode == "rack" {
        p.result.nozzle_group = Some(orca_gcode::processor::NozzleGroup {
            first: vec![0, 1],
            extruders: [(0, 0), (1, 1), (2, 1)].into(),
            ..Default::default()
        });
    }
    if !bench {
        p.configure_exclusion_volume_path_check();
    }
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
    extra(&r) + &out + &dump(r)
}
fn extra(r: &orca_gcode::processor::ProcessorResult) -> String {
    use orca_gcode::processor::MoveType;
    let mut s = String::new();
    let m = &r.settings;
    for v in [m.printable_height, m.z_offset, r.belt_tilt, r.belt_z_origin] {
        write!(s, "{:x} ", v.to_bits()).unwrap();
    }
    write!(
        s,
        "{:x} {:x} {:x} {:x} {:x} ",
        m.machine_frame_transform_active as u8,
        m.spiral_vase as u8,
        m.filaments_count,
        m.backtrace_enabled as u8,
        m.bed_type.map_or(7, |x| x as u8)
    )
    .unwrap();
    for x in r.skippable_time {
        write!(s, "{:x} ", x.to_bits()).unwrap();
    }
    s.push_str("D\n");
    for v in [&m.printable_area, &m.bed_exclude_area, &m.wrapping_exclude_area] {
        for p in v.iter().flatten() {
            write!(s, "{:x} ", p.to_bits()).unwrap();
        }
        s.push_str("A\n");
    }
    write!(s, "{}|{}|", m.ids.print, m.ids.printer).unwrap();
    for x in m.ids.filament.iter().chain(&m.extruder_colors) {
        write!(s, "{x}|").unwrap();
    }
    s.push('\n');
    let f = &r.filament.usage;
    for v in [&f.diameters, &f.densities, &f.costs] {
        for x in v {
            write!(s, "{:x} ", x.to_bits()).unwrap();
        }
        s.push_str("F\n");
    }
    for (v, k) in [
        (&m.required_nozzle_hrc, "I"),
        (&m.vitrification, "I"),
        (&m.printer_extruder_id, "I"),
        (&m.nozzle_type, "N"),
        (&m.extruder_type, "X"),
    ] {
        for x in v {
            write!(s, "{x:x} ").unwrap();
        }
        writeln!(s, "{k}").unwrap();
    }
    for x in &m.printer_extruder_variant {
        write!(s, "{x}|").unwrap();
    }
    s.push('\n');
    for (x, b) in r.position.position.into_iter().zip(r.position.axis_known) {
        write!(s, "{:x} {:x} ", x.to_bits(), b as u8).unwrap();
    }
    write!(s, "{:x} ", r.exclusion_checked as u8).unwrap();
    if let Some(h) = &r.exclusion_hit {
        write!(
            s,
            "{:x} {:x} {:x} {:x} {:x} {:x} ",
            h.gcode_id, h.move_id, h.kind as u8, h.extruder, h.region, h.unknown_z as u8
        )
        .unwrap();
    }
    s.push_str("P\n");
    let code = |kind| match kind {
        MoveType::ColorChange => 0,
        MoveType::PausePrint => 1,
        MoveType::ToolChange => 2,
        _ => 4,
    };
    for i in 0..2 {
        for (kind, t, left) in r.custom_gcode_times(i, true) {
            write!(s, "{:x} {:x} {:x} ", code(kind), t.to_bits(), left.to_bits()).unwrap();
        }
        s.push_str("K\n");
    }
    for v in &r.custom {
        writeln!(s, "{:x} {:x} {:x} {}|", v.z.to_bits(), code(v.kind), v.tool, v.color).unwrap();
    }
    s
}
fn dump(r: orca_gcode::processor::ProcessorResult) -> String {
    let mut s = String::new();
    if !r.filename.as_os_str().is_empty() {
        s += &extra(&r);
    }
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
            &std::env::args().nth(4).unwrap_or_default()
        )
    );
}
#[test]
fn processor() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/motion.txt"), 1, false, false, ""),
        include_str!("../../../oracle/gcode/motion.out")
    );
}
#[test]
fn virtual_moves_and_elegoo() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/virtual.txt"), 1, false, false, ""),
        include_str!("../../../oracle/gcode/virtual.out")
    );
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/elegoo.txt"), 1, true, true, "elegoo"),
        include_str!("../../../oracle/gcode/elegoo.out")
    );
}
#[test]
fn nozzle_change() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/nozzles.txt"), 1, true, true, "rack"),
        include_str!("../../../oracle/gcode/nozzles.out")
    );
}
#[test]
fn command_case_origin_and_long_path() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/commands.txt"), 1, false, false, ""),
        include_str!("../../../oracle/gcode/commands.out")
    );
}

#[test]
fn opened_plate_with_missing_offsets_and_default_bed() {
    let path = std::path::Path::new("../gcode-viewer/tests/offset.gcode");
    assert_eq!(
        dump(GCodeProcessor::process_file(path).unwrap()),
        include_str!("../../gcode-viewer/tests/offset.processor")
    );
}
