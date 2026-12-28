use orca_config::{
    enums::{ConfigEnum, GCodeFlavor},
    static_config::PrintConfig,
};
use orca_gcode::processor::GCodeProcessor;
use std::fmt::Write;
fn replay(input: &str, flavor: i32, bbl: bool, multi: bool) -> String {
    let mut c = PrintConfig {
        gcode_flavor: GCodeFlavor::from_i32(flavor).unwrap(),
        machine_max_junction_deviation: vec![0.017],
        ..Default::default()
    };
    if multi {
        c.filament_diameter = vec![1.75, 1.75];
        c.filament_map = vec![1, 1];
    }
    let mut p = GCodeProcessor::with_printer(c, bbl);
    p.process_buffer(input);
    let r = p.finalize();
    let mut s = String::new();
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
    for (i, v) in r.filament.usage.total {
        write!(s, "{i:x} {:x} ", v.to_bits()).unwrap();
    }
    s.push_str("V\n");
    s
}
fn main() {
    print!(
        "{}",
        replay(
            &std::io::read_to_string(std::io::stdin()).unwrap(),
            std::env::args().nth(1).unwrap().parse().unwrap(),
            std::env::args().len() > 2,
            std::env::args().len() > 3
        )
    );
}
#[test]
fn processor() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/motion.txt"), 1, false, false),
        include_str!("../../../oracle/gcode/motion.out")
    );
}
