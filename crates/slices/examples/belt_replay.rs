use orca_geometry::{Axis, BoundingBoxf3, EPSILON, Transformation};
use orca_slices::belt::{BeltConfig, BeltVolume};
use std::{fmt::Write, io};
fn replay(line: &str) -> String {
    let mut nums = line.split_whitespace().map(|x| x.parse::<f64>().unwrap());
    let mut read = || nums.next().unwrap();
    let enabled = read() != 0.;
    let infinite_y = read() != 0.;
    let axis = [None, Some(Axis::X), Some(Axis::Y), Some(Axis::Z)][read() as usize];
    let angle_deg = read();
    let decoupled = read() != 0.;
    let frame_tilt_deg = decoupled.then_some(read());
    let remap = std::array::from_fn(|_| read() as u8);
    let cfg =
        BeltConfig { enabled, infinite_y, axis, angle_deg, frame_tilt_deg, remap, printable_max: [217., 233., 310.] };
    let b = BoundingBoxf3::new(std::array::from_fn(|_| read()), std::array::from_fn(|_| read()));
    let object = Transformation { matrix: std::array::from_fn(|_| std::array::from_fn(|_| read())) };
    let data: Vec<_> = (0..read() as usize)
        .map(|_| {
            let part = read() != 0.;
            let mut t = Transformation::default();
            t.set_offset(std::array::from_fn(|_| read()));
            let vertices: [[f32; 3]; 3] = std::array::from_fn(|_| std::array::from_fn(|_| read() as f32));
            (part, t, vertices)
        })
        .collect();
    let volumes: Vec<_> = data
        .iter()
        .map(|&(model_part, transform, ref vertices)| BeltVolume { model_part, transform, vertices })
        .collect();
    let mut out = String::new();
    let mut emit = |x: f64| write!(out, "{:x} ", x.to_bits()).unwrap();
    emit(cfg.axis_remap_enabled() as u8 as f64);
    emit(cfg.has_rotation() as u8 as f64);
    cfg.physical_tilt().into_iter().for_each(&mut emit);
    for t in [cfg.build_forward_transform(), cfg.build_gcode_back_transform()] {
        t.matrix.into_iter().flatten().for_each(&mut emit);
    }
    let edge = cfg.infinite_axis_edge();
    emit(edge.map_or(-1., |e| e.0 as f64));
    emit(edge.is_some_and(|e| e.1) as u8 as f64);
    let f = cfg.floor_shear();
    emit((f.shear_factor.abs() > EPSILON) as u8 as f64);
    emit(f.shear_factor);
    emit(f.from_axis as f64);
    emit(f.frame_margin());
    let (h, f) = cfg.compute_belt_height_and_floor(b, b.max[2] - b.min[2]);
    emit(h);
    emit(f.z_shift);
    let (t, z) = cfg.apply_preslice_transforms(object, &volumes);
    t.matrix.into_iter().flatten().for_each(&mut emit);
    emit(z.unwrap_or(-999.));
    out.pop();
    out
}
fn main() {
    for line in io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference() {
    for line in include_str!("../tests/belt.txt").lines() {
        let (input, expected) = line.split_once('\t').unwrap();
        assert_eq!(replay(input), expected);
    }
}
