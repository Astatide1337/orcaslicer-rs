use super::{MoveType, ProcessorResult, Role};
use crate::kinematics::MachineFrameTransform;
use orca_config::{enums::BeltRotationAxis, static_config::PrintConfig};
use orca_geometry::{BoundingBox, Extents, Point, Polygon, Scale, intersection};
use std::collections::BTreeMap;

pub struct PrintLimits<'a> {
    pub extruders: usize,
    pub plate: &'a [[f64; 2]],
    pub height: f64,
    pub offset: [f64; 2],
    pub exclusions: &'a [Vec<Polygon>],
    pub heights: &'a [f64],
    pub filament_map: &'a [i32],
    pub forbidden: &'a [Vec<usize>],
    pub scale: Scale,
}
#[derive(Default)]
pub struct PrintCheck {
    pub error_code: u32,
    pub area: BTreeMap<usize, Vec<(usize, i32)>>,
    pub height: BTreeMap<usize, Vec<(usize, i32)>>,
    pub limit_filament_maps: Vec<u64>,
}
fn open_edge(c: &PrintConfig, b: &mut BoundingBox) {
    if !c.belt_printer || !c.belt_printer_infinite_y {
        return;
    }
    let y = c.belt_slice_rotation == BeltRotationAxis::Y;
    let reversed = (y || c.belt_slice_rotation == BeltRotationAxis::X)
        && c.belt_slice_rotation_angle.abs() > crate::EPSILON
        && y != (c.belt_slice_rotation_angle < 0.);
    for (i, remap) in [c.gcode_remap_x as usize, c.gcode_remap_y as usize].into_iter().enumerate().rev() {
        if remap % 3 == usize::from(!y) {
            let (p, x) = if reversed == (remap >= 3) { (&mut b.max, i64::MAX) } else { (&mut b.min, i64::MIN) };
            if i == 0 {
                p.x = x
            } else {
                p.y = x
            }
            break;
        }
    }
}
impl ProcessorResult {
    pub fn check_multi_extruder_gcode_valid(&self, c: &PrintConfig, l: &PrintLimits<'_>) -> PrintCheck {
        let mut result = PrintCheck { limit_filament_maps: vec![0; l.filament_map.len()], ..Default::default() };
        let [ox, oy] = l.offset;
        let shift = Point::new_scale(l.scale, ox, oy);
        let mut bed = BoundingBox::default();
        for &[x, y] in l.plate {
            bed.merge(Point::new_scale(l.scale, x, y));
        }
        bed.translate(shift);
        bed.offset(l.scale.scale(2.));
        open_edge(c, &mut bed);
        let frame = MachineFrameTransform::new(c);
        let mut paths = BTreeMap::new();
        for v in &self.moves {
            if v.kind != MoveType::Extrude || v.role == Role::Custom {
                continue;
            }
            let [x, y, z] = v.position.map(f64::from);
            let tool = v.tool as usize;
            let (x, y, h) = if frame.is_active() {
                let [dx, dy] = c.extruder_offset.get(tool).copied().unwrap_or_default().map(|x| x as f32 as f64);
                let [u, v, h] = frame.apply_inverse([x - ox - dx, y - oy - dy, z + c.z_offset as f32 as f64]);
                (u + ox, v + oy, h as f32)
            } else {
                (x, y, v.print_z)
            };
            let (b, top) =
                paths.entry((v.object_label_id.unwrap_or(-1), tool)).or_insert((BoundingBox::default(), 0f32));
            // The reference Eigen packet min/max compares signed 32-bit halves.
            // A long relative path can cross 2^31 scaled units.
            let p = Point::rounded(l.scale.scale(x), l.scale.scale(y));
            if b.defined {
                let key = |v: i64| (v >> 32, v as i32);
                for (lo, hi, q) in [(&mut b.min.x, &mut b.max.x, p.x), (&mut b.min.y, &mut b.max.y, p.y)] {
                    if key(q) < key(*lo) {
                        *lo = q;
                    }
                    if key(q) > key(*hi) {
                        *hi = q;
                    }
                }
            } else {
                b.merge(p);
            }
            *top = top.max(h);
        }
        for ((obj, id), (mut b, h)) in paths {
            let Some(&e) = l.filament_map.get(id).filter(|&&e| e > 0) else { continue };
            let e = (e - 1) as usize;
            if l.plate.len() >= 3 && !(bed.contains(b.min) && bed.contains(b.max)) {
                result.error_code |= 4;
                result.area.entry(e).or_default().push((id, obj));
            }
            if !c.belt_printer && h as f64 > l.height {
                result.error_code |= 8;
                result.height.entry(e).or_default().push((id, obj));
            }
            if l.extruders > 1 {
                b.offset(l.scale.scaled_epsilon());
                b.translate(-shift);
                let mut mask = 0u64;
                for (i, polys) in l.exclusions.iter().take(64).enumerate() {
                    if !polys.is_empty() && polys.extents().overlap(b) && !intersection(polys, &b.polygon()).is_empty()
                    {
                        mask |= 1 << i;
                    }
                }
                if e < 64 && mask & (1 << e) != 0 {
                    result.error_code |= 1;
                    result.area.entry(e).or_default().push((id, obj));
                }
                if !c.belt_printer && l.heights.get(e).is_some_and(|&max| h as f64 > max) {
                    result.error_code |= 2;
                    result.height.entry(e).or_default().push((id, obj));
                    if e < 64 {
                        mask |= 1 << e;
                    }
                }
                result.limit_filament_maps[id] |= mask;
            }
        }
        for (i, ids) in l.forbidden.iter().take(64).enumerate() {
            for &id in ids {
                if let Some(mask) = result.limit_filament_maps.get_mut(id) {
                    *mask |= 1 << i;
                }
            }
        }
        result
    }
}
