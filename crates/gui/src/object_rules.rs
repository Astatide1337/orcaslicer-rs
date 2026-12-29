//! GUI_ObjectList.cpp is_splittable, can_merge_to_single_object, primitive_angle_step.
use std::f64::consts::TAU;

pub fn step(radius: f64) -> f64 {
    (2. * (1. - (0.002 / radius).min(1.)).acos()).clamp(TAU / 720., TAU / 16.)
}

pub fn split(part: bool, volumes: usize, disconnected: bool, to_objects: bool) -> bool {
    if to_objects { !part && (volumes > 1 || disconnected) } else { (part || volumes == 1) && disconnected }
}

pub fn can_merge(volumes: usize) -> bool {
    volumes > 1
}
