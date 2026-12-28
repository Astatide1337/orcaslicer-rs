//! Layer fill generators, boundary connections and extrusion assembly.
//! Paths retain linear segments here. ArcFitter runs at the toolpath simplification boundary.
mod pattern;
pub use pattern::{Pattern, infill_direction, pattern_from_name};
pub mod adaptive;
mod adaptive_tpms;
pub mod lightning;
pub mod random;
pub use adaptive_tpms::{AdaptiveTpms, Equation};
mod field;
pub use field::{AdaptiveInfillField, FieldSlice};
mod marching;
mod rectilinear;
pub use rectilinear::{LockedRegions, SweepLayer, sample_grid_pattern};
mod connect;
mod spiral;
mod walls;
pub use orca_config::enums::SurfaceFillOrder;
use walls::Wall;
pub use walls::WallPattern;
mod plane;
pub use plane::{PlaneBounds, PlanePath};
mod honeycomb3;
pub use honeycomb3::HoneycombLayer;
mod cross_hatch;
mod gyroid;
mod join;
pub use join::join_close_ends;
use orca_toolpath::{ExtrusionAttributes, ExtrusionEntityCollection, ExtrusionRole, Flow, FlowError};
mod gap;
mod honeycomb;
mod line;
mod smooth;
mod variable;
pub use gap::{GapFill, GapFillError};
pub use variable::{thick_polyline_to_multi_path, variable_width};
mod tpms_d;
use orca_geometry::*;
pub use smooth::smooth_corners;

#[derive(Clone, Copy, Debug)]

pub struct FillParams {
    pub density: f32,
    pub anchor_length: f32,
    pub anchor_length_max: f32,
    pub dont_sort: bool,
    pub multiline: i32,
    pub order: SurfaceFillOrder,
    pub dont_adjust: bool,
    pub smooth_factor: f64,
    pub resolution: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Fill {
    pub spacing: f64,
    pub overlap: f64,
    pub loop_clipping: Coord,
    pub scale: Scale,
}

pub fn adjust_solid_spacing(width: Coord, distance: Coord) -> Coord {
    let span = width as f64 - EPSILON;
    let intervals = (span / distance as f64) as Coord;
    if intervals == 0 {
        return distance;
    }
    let adjusted = (span / intervals as f64) as Coord;
    if adjusted as f64 / distance as f64 > 1.2 { (distance as f64 * 1.2 + 0.5).floor() as Coord } else { adjusted }
}
pub fn multiline_fill(lines: &mut Vec<Polyline>, count: i32, spacing: f32, scale: Scale) {
    if count <= 1 {
        return;
    }
    lines.retain(MultiPoint::is_valid);
    if lines.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(count as usize * lines.len());
    for i in 0..=(count - 1) / 2 {
        let t = (i as f32 * spacing) as f64 + if count % 2 == 0 { 0.5 * spacing as f64 } else { 0. };
        if t == 0. {
            out.extend_from_slice(lines);
            continue;
        }
        let delta = scale.scale(t) as f32;
        for ring in offset_lines(lines, delta, Join::MITER, EndType::Round, 0.002 * delta as f64) {
            if ring.is_valid() {
                out.push(ring.split_at_index(0).unwrap())
            }
        }
    }
    *lines = out;
}
impl Fill {
    pub fn regions(&self, surface: &ExPolygon) -> Vec<ExPolygon> {
        offset_ex(surface, self.scale.scale(self.overlap - 0.5 * self.spacing) as f32, Join::MITER)
    }
    pub fn concentric(&mut self, surface: &ExPolygon, params: FillParams) -> Vec<Polyline> {
        self.concentric_regions(self.regions(surface), params)
    }
    fn concentric_regions(&mut self, regions: Vec<ExPolygon>, params: FillParams) -> Vec<Polyline> {
        let mut out = vec![];
        for region in regions {
            let min = (self.scale.scale(self.spacing) * params.multiline as f64) as Coord;
            let mut step = (min as f32 / params.density) as Coord;
            if min <= 0 || step <= 0 || params.density <= 0. {
                continue;
            }
            if params.density > 0.9999 && !params.dont_adjust {
                step = adjust_solid_spacing(region.extents().size().x, step);
                self.spacing = self.scale.unscaled(step);
            }
            let contraction = self.scale.scale(0.5 * (params.multiline - 1) as f64 * self.spacing);
            let mut last = offset_ex(&region, -(contraction as f32), Join::MITER);
            let contracted = last.clone();
            let mut rings = vec![];
            while !last.is_empty() {
                rings.extend(last.paths().map(|p| Polygon::new(p.to_vec())));
                last = offset2_ex(&last, -((step + min / 2) as f32), (min / 2) as f32, Join::MITER);
            }
            for ring in &mut rings {
                smooth_corners(
                    &mut ring.points,
                    true,
                    params.smooth_factor,
                    self.scale.scale(params.resolution.max(0.005)),
                    0.5 * step as f64,
                    |a, b| {
                        [0.25, 0.5, 0.75].into_iter().all(|t| {
                            let p =
                                Point::new((a[0] + t * (b[0] - a[0])) as Coord, (a[1] + t * (b[1] - a[1])) as Coord);
                            contracted.iter().any(|r| r.contains(p, true))
                        })
                    },
                );
            }
            let mut loops = union_pt_chained_outside_in(&rings);
            if params.order == SurfaceFillOrder::Outward {
                loops.reverse()
            }
            let first = out.len();
            let mut pos = Point::new(0, 0);
            for ring in loops {
                let i = pos.nearest_point_index(&ring.points).unwrap();
                pos = ring.points[i];
                out.push(ring.split_at_index(i).unwrap());
            }
            // Upstream expands the accumulated output, then clips only the new suffix.
            multiline_fill(&mut out, params.multiline, self.spacing as f32, self.scale);
            let mut index = 0;
            out.retain_mut(|p| {
                index += 1;
                if index <= first {
                    return true;
                }
                p.clip_end(self.loop_clipping as f64);
                p.is_valid()
            });
        }
        out
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FillExtrusion {
    pub flow: Flow,
    pub role: ExtrusionRole,
    pub using_internal_flow: bool,
    pub can_reverse: bool,
    pub no_sort: bool,
    pub keep_fill_order: bool,
    pub flow_calibration: bool,
}
impl Fill {
    /// Constant-width portion of fill_surface_extrusion, before gap insertion.
    pub fn extrusion(
        &self,
        mut paths: Vec<Polyline>,
        params: FillExtrusion,
    ) -> Result<Option<ExtrusionEntityCollection>, FlowError> {
        if paths.is_empty() {
            return Ok(None);
        }
        let flow =
            if params.using_internal_flow { params.flow } else { params.flow.with_spacing(self.spacing as f32)? };
        let keep = params.keep_fill_order || (params.role == ExtrusionRole::TopSolidInfill && params.flow_calibration);
        let mut out = ExtrusionEntityCollection { no_sort: params.no_sort || keep, ..Default::default() };
        if params.role == ExtrusionRole::InternalInfill && !out.no_sort {
            join_close_ends(&mut paths, self.scale.scale(2. * self.spacing), params.can_reverse, self.scale);
        }
        let attributes = ExtrusionAttributes {
            role: params.role,
            width: flow.width,
            height: params.flow.height,
            mm3_per_mm: flow.mm3_per_mm()?,
        };
        attributes.append_paths(&mut out.entities, &paths, params.can_reverse && !keep);
        Ok(Some(out))
    }
}
