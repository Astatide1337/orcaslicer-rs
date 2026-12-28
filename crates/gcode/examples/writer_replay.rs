use orca_config::enums::ArcFittingMode;
use orca_config::{
    enums::{ConfigEnum, GCodeFlavor},
    static_config::PrintConfig,
};
use orca_gcode::{GCodeWriter, LiftType};
use std::io::Read;

fn replay(s: &str) -> String {
    let mut it = s.split_whitespace();
    let mut out = String::new();
    while let Some(flavor) = it.next() {
        let flags: u32 = it.next().unwrap().parse().unwrap();
        let n: usize = it.next().unwrap().parse().unwrap();
        let c = PrintConfig {
            gcode_flavor: GCodeFlavor::from_i32(flavor.parse().unwrap()).unwrap(),
            use_relative_e_distances: flags & 1 != 0,
            single_extruder_multi_material: flags & 2 != 0,
            high_precision_gcode: flags & 4 != 0,
            use_firmware_retraction: flags & 8 != 0,
            manual_filament_change: flags & 16 != 0,
            auxiliary_fan: flags & 32 != 0,
            part_cooling_fan_min_pwm: 19,
            filament_map: vec![1, 1, 2],
            retraction_length: vec![0.7, 0.4],
            retract_restart_extra: vec![0.013],
            retract_before_wipe: vec![40.],
            travel_slope: vec![30.],
            z_hop: vec![0.4],
            enable_arc_fitting: if flags & 8 != 0 { ArcFittingMode::Enabled } else { ArcFittingMode::Disabled },
            accel_to_decel_enable: flags & 4 != 0,
            accel_to_decel_factor: 42.57,
            ..Default::default()
        };
        let mut w = GCodeWriter::new(c, vec![0, 1, 2]);
        w.full_gcode_comment = flags & 256 == 0;
        w.bbl = flags & 64 != 0;
        if flags & 128 != 0 {
            w.kinematics.remap = [1, 3, 2];
        }
        out += &w.preamble();
        out += &w.toolchange(0, -1);
        for _ in 0..n {
            let op = it.next().unwrap();
            let i: i32 = it.next().unwrap().parse().unwrap();
            let b = it.next().unwrap() == "1";
            let [x, y, z]: [f64; 3] = std::array::from_fn(|_| it.next().unwrap().parse().unwrap());
            let lift = [LiftType::Normal, LiftType::Spiral, LiftType::Slope][i as usize];
            let a = ((x + 200.) * 100.) as u32;
            match op {
                "l" => out += &w.lazy_lift(lift, b),
                "L" => out += &w.eager_lift(lift),
                "U" => out += &w.unlift(),
                "X" => out += &w.travel_to_xy([x, y], "xy"),
                "Z" => out += &w.travel_to_z(z, "z", b),
                "V" => out += &w.travel_to_xyz([x, y, z], "xyz", b),
                "F" => w.first_layer = b,
                "A" | "B" => out += &w.set_acceleration(a, op == "B"),
                "J" => {
                    out += &w.set_jerk_xy(x / 10.);
                    out += &w.set_junction_deviation(z);
                }
                "K" => {
                    if w.config().gcode_flavor == GCodeFlavor::Klipper {
                        out += &w.set_accel_and_jerk(a, y / 10.).unwrap();
                    }
                }
                "I" => {
                    out += &w
                        .set_input_shaping(
                            ['A', 'X', 'Y'][i as usize],
                            z.abs() as f32,
                            x.abs() as f32,
                            if b { "mzv" } else { "Disable" },
                        )
                        .unwrap_or_else(|e| format!("{e}\n"))
                }
                "e" => w.extrude_to_xy(&mut out, [x, y], (!b).then_some(z), "move"),
                "v" => w.extrude_to_xyz(&mut out, [x, y, z], (!b).then_some(x), ""),
                "a" => w.extrude_arc_to_xy(&mut out, [x, y], [0.1, -0.2], Some(z), b, "arc"),
                "t" => out += &w.toolchange(i as usize, -1),
                "s" => w.set_speed(&mut out, 1000. + x, "speed", ";marker"),
                "f" => {
                    out += &w.set_fan(i as u32 * 5);
                    out += &w.set_additional_fan(i as u32 * 5);
                    out += &w.set_exhaust_fan(i * 5);
                }
                "p" => out += &w.set_pressure_advance(z, i - 1),
                "r" => out += &w.retract(b, z, false),
                "u" => out += &w.unretract(z as f32),
                "z" => out += &w.reset_e(b),
                "h" => {
                    out += &w.set_temperature(200 + i as u32, b, i);
                    out += &w.set_bed_temperature(60 + i, b);
                    out += &w.set_chamber_temperature(40 + i, b);
                }
                "q" => w.force_standard_precision = b,
                "m" => out += &w.update_progress(98 + i as u32, 100, b),
                _ => panic!(),
            }
        }
        out += w.postamble();
    }
    out
}
fn main() {
    let mut s = String::new();
    std::io::stdin().read_to_string(&mut s).unwrap();
    print!("{}", replay(&s));
}
#[test]
fn mixed_calls() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/writer.txt")),
        include_str!("../../../oracle/gcode/writer.gcode")
    );
}
