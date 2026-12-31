use orca_config::static_config::PrintConfig;
use orca_gcode::{Extruders, emit_axis};
use std::{fmt::Write, io::Read};

fn replay(input: &str) -> String {
    let mut out = String::new();
    let mut it = input.split_whitespace();
    use orca_config::enums::{BeltRotationAxis, ConfigEnum};
    use orca_gcode::kinematics::{MachineFrameTransform, MachineKinematics};
    let mut c = PrintConfig { belt_printer: true, ..Default::default() };
    for _ in 0..it.next().unwrap().parse::<usize>().unwrap() {
        c.belt_slice_rotation = BeltRotationAxis::from_i32(it.next().unwrap().parse().unwrap()).unwrap();
        let world = it.next().unwrap() == "1";
        c.belt_frame_tilt_decouple = it.next().unwrap() == "1";
        c.belt_slice_rotation_angle = it.next().unwrap().parse().unwrap();
        c.belt_frame_tilt_angle = it.next().unwrap().parse().unwrap();
        let mut k = MachineKinematics::default();
        k.remap = std::array::from_fn(|_| it.next().unwrap().parse().unwrap());
        k.build_volume_max = [250., 300., 350.];
        let p = std::array::from_fn(|_| it.next().unwrap().parse().unwrap());
        for belt in [false, true] {
            if belt {
                k.install_belt(&c, world);
            }
            for v in k.to_machine(p) {
                write!(out, "{:x} ", v.to_bits()).unwrap();
            }
            write!(out, "{}{}", k.must_emit_all_axes() as u8, k.supports_arc_moves() as u8).unwrap();
        }
        for v in MachineFrameTransform::new(&c).apply_inverse(p) {
            write!(out, "{:x} ", v.to_bits()).unwrap();
        }
        out.push_str("K\n");
    }
    while let Some(shared) = it.next() {
        let config = PrintConfig {
            single_extruder_multi_material: shared == "1",
            use_relative_e_distances: it.next() == Some("1"),
            filament_map: vec![1, 1, 2],
            filament_diameter: vec![1.75, 2.85],
            filament_flow_ratio: vec![0.97, 1.02, 1.01],
            ..PrintConfig::default()
        };
        let mut e = Extruders::new(config, 3);
        for _ in 0..it.next().unwrap().parse::<usize>().unwrap() {
            let i = it.next().unwrap().parse().unwrap();
            let op = it.next().unwrap();
            let x = it.next().unwrap().parse().unwrap();
            let y = it.next().unwrap().parse().unwrap();
            let high = it.next().unwrap() == "1";
            let mut d = 0.;
            match op {
                "e" => d = e.extrude(i, x),
                "r" => d = e.retract(i, x, y),
                "u" => d = e.unretract(i),
                "z" => e.reset_e(i),
                "s" => e.set_retracted(i, x, y).unwrap(),
                "p" => e.set_position(i, x),
                "c" => e.set_config_index(i, x as i32),
                "a" => e.reset(i),
                _ => panic!(),
            }
            write!(out, "{:x} ", d.to_bits()).unwrap();
            for j in 0..3 {
                for v in [
                    e.e(j),
                    e.position(j),
                    e.retracted(j),
                    e.restart_extra(j),
                    e.used_filament(j),
                    e.extruded_volume(j),
                    e.e_per_mm3(j),
                ] {
                    write!(out, "{:x} ", v.to_bits()).unwrap();
                }
            }
            let v = e.e_to_emit(i, high, y);
            write!(out, "{:x} G1", v.to_bits()).unwrap();
            let digits = 3 + usize::from(high);
            emit_axis(&mut out, 'X', x, digits);
            emit_axis(&mut out, 'Y', y, digits);
            emit_axis(&mut out, 'E', v, digits + 2);
            emit_axis(&mut out, 'F', x, 3);
            out.push('\n');
        }
    }
    out
}
fn main() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    print!("{}", replay(&input));
}
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference_sequences() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/input.txt")),
        include_str!("../../../oracle/gcode/output.txt")
    );
}
