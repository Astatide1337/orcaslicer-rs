//! ExclusionVolumePathCheck.cpp
use super::*;
use orca_config::DynamicConfig;
use orca_geometry::{Line, MultiPoint, Point, Polygon, Scale, segments_intersect};
#[derive(Clone, Copy, Default)]
pub struct PositionState {
    pub position: [f64; 3],
    pub axis_known: [bool; 3],
}
pub struct ExclusionHit {
    pub move_id: usize,
    pub gcode_id: u32,
    pub kind: MoveType,
    pub extruder: usize,
    pub region: usize,
    pub unknown_z: bool,
}
struct Region {
    shape: Polygon,
    lo: f64,
    hi: f64,
}
impl Region {
    fn intersects(&self, a: [f64; 4], b: [f64; 4], offset: [f64; 2], known: bool) -> bool {
        const EPS: f64 = 1e-6;
        let (mut first, mut last) = (0., 1.);
        if known {
            if a[2].max(b[2]) < self.lo - EPS || a[2].min(b[2]) > self.hi + EPS {
                return false;
            }
            let dz = b[2] - a[2];
            if dz.abs() < EPS {
                if a[2] < self.lo - EPS || a[2] > self.hi + EPS {
                    return false;
                }
            } else {
                let u = (self.lo - a[2]) / dz;
                let v = (self.hi - a[2]) / dz;
                if u.min(v).max(0.) > u.max(v).min(1.) + EPS {
                    return false;
                }
                first = u.min(v).clamp(0., 1.);
                last = u.max(v).clamp(0., 1.);
            }
        }
        let point = |t: f64| {
            let [x, y] = std::array::from_fn(|i| {
                let start = a[i] + offset[i];
                start + t * ((b[i] + offset[i]) - start)
            });
            Point::new_scale(Scale::Standard, x, y)
        };
        let (p, q) = (point(first), point(last));
        self.shape.contains(p, true)
            || self.shape.contains(q, true)
            || (p != q && self.shape.lines().any(|edge| segments_intersect(Line::new(p, q), edge)))
    }
}
#[derive(Default)]
pub(super) struct Checker {
    groups: Vec<Vec<Region>>,
}
impl GCodeProcessor {
    pub fn current_position(&self) -> PositionState {
        PositionState { position: std::array::from_fn(|i| self.pos.end[i]), axis_known: self.pos.known }
    }
    pub fn configure_exclusion_volume_path_check(&mut self) {
        let mut d = DynamicConfig::default();
        for k in [
            "printable_height",
            "bed_exclude_volumes",
            "extruder_bed_exclude_volumes",
            "bed_exclude_volume_mode",
            "extruder_offset",
            "nozzle_diameter",
        ] {
            if let Some(v) = self.config.option(k) {
                d.insert(k, v);
            }
        }
        self.exclusion.groups = d
            .get_bed_excluded_regions_by_extruder()
            .into_iter()
            .map(|regions| {
                regions
                    .into_iter()
                    .filter(|v| v.collision && v.polygon.len() >= 3 && v.z_max >= v.z_min)
                    .map(|v| Region {
                        lo: v.z_min,
                        hi: v.z_max,
                        shape: Polygon::new(
                            v.polygon.into_iter().map(|[x, y]| Point::new(x as i64, y as i64)).collect(),
                        ),
                    })
                    .collect()
            })
            .collect();
        self.result.exclusion_checked = true;
        self.result.exclusion_hit = None;
    }
    pub(super) fn check_motion(&mut self, kind: MoveType, start: [bool; 3]) {
        if self.result.exclusion_hit.is_some()
            || self.pos.homing
            || !start[0]
            || !start[1]
            || !self.pos.known[0]
            || !self.pos.known[1]
        {
            return;
        }
        let known = start[2] && self.pos.known[2];
        let active = self
            .tags
            .tool
            .map(|_| self.tags.rack.active.unwrap_or_else(|| self.extruder()))
            .filter(|&i| i < self.exclusion.groups.len());
        for (extruder, regions) in self.exclusion.groups.iter().enumerate() {
            if active.is_some_and(|e| extruder != e) {
                continue;
            }
            let offset = self.config.extruder_offset.get(extruder).copied().unwrap_or_default();
            if let Some(region) = regions.iter().position(|r| r.intersects(self.pos.start, self.pos.end, offset, known))
            {
                self.result.exclusion_hit = Some(ExclusionHit {
                    kind,
                    gcode_id: self.status.line,
                    move_id: self.result.moves.len(),
                    region,
                    extruder,
                    unknown_z: !known,
                });
                return;
            }
        }
    }
}
