//! Adaptive and support cubic fill share a triangle-refined octree.
use super::*;
mod octree;
pub use octree::{Octree, to_octree, to_world, triangle_intersects};
mod hooks;
mod multi;
impl Fill {
    pub fn adaptive_cubic(
        &self,
        surface: &ExPolygon,
        params: FillParams,
        tree: &Octree,
        z: f64,
        layer: usize,
        thickness_layers: usize,
    ) -> Vec<Polyline> {
        let mut out = vec![];
        let lines = tree.lines(z, self.scale);
        for region in self.regions(surface) {
            let mut paths = vec![];
            if params.multiline > 1 {
                let width = self.scale.scale(self.spacing) * params.multiline as f64;
                let mut bb = region.extents();
                bb.offset((4. * width) as Coord as f64);
                paths = multi::multiline(
                    &lines,
                    width,
                    0.5 * self.scale.scale(self.spacing),
                    layer / thickness_layers.max(1) % 3,
                    bb,
                    self.scale,
                )
            }
            if paths.is_empty() {
                paths = lines.iter().map(|l| Polyline::new(vec![l.a, l.b])).collect()
            }
            multiline_fill(&mut paths, params.multiline, self.spacing as f32, self.scale);
            let mut paths = intersection_pl(&paths, &region);
            if params.multiline > 1 {
                join_close_ends(&mut paths, self.scale.scaled_epsilon(), true, self.scale)
            } else {
                for p in &mut paths {
                    if p.points.len() > 2 {
                        p.points.drain(1..p.points.len() - 1);
                    }
                }
            }
            if params.multiline == 1 && paths.len() > 1 {
                hooks::connect(&mut paths, &region, self, params)
            }
            out.extend(self.chain_or_connect(paths, &region, params))
        }
        out
    }
}

/// One spacing per printing region. A zero entry skips octree construction.
pub fn adaptive_fill_line_spacing(
    config: &orca_config::static_config::PrintRegionConfig,
    max_nozzle: f64,
    has_fill: bool,
) -> f64 {
    use orca_config::enums::InfillPattern::{AdaptiveCubic, SupportCubic};
    if !has_fill
        || config.sparse_infill_density <= 0.
        || !matches!(config.sparse_infill_pattern, AdaptiveCubic | SupportCubic)
    {
        return 0.;
    }
    let mut width = config.sparse_infill_line_width.abs_value(max_nozzle);
    if width == 0. {
        width = Flow::auto_extrusion_width(orca_toolpath::FlowRole::Infill, max_nozzle as f32) as f64
    }
    width / ((config.sparse_infill_density / 100.) * 0.333_333_34_f32 as f64) * config.fill_multiline as f64
}
