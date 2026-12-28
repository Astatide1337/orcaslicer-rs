//! Arachne supplies walls in inset order. Surface fill owns their print order.
use super::*;
pub(crate) struct Wall {
    pub inset: usize,
    pub closed: bool,
    pub line: ThickPolyline,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WallPattern {
    Concentric,
    ConcentricInternal,
    SpiralInset,
}
impl Fill {
    /// For ConcentricInternal supply the no-overlap regions, otherwise the unoffset surface.
    pub fn concentric_arachne(
        &mut self,
        surfaces: &[ExPolygon],
        pattern: WallPattern,
        params: FillParams,
        flow: Flow,
        dimensions: [f64; 2],
    ) -> Result<Vec<ThickPolyline>, orca_voronoi::BvError> {
        let [min_nozzle, layer_height] = dimensions;
        let internal = pattern == WallPattern::ConcentricInternal;
        let spiral = pattern == WallPattern::SpiralInset;
        let mut out = vec![];
        for surface in surfaces {
            if !internal && (params.density <= 0.9999 || params.dont_adjust) {
                for region in self.regions(surface) {
                    let width = self.scale.scaled(self.spacing);
                    let paths = if spiral {
                        self.spiral_inset_regions(vec![region], params)
                    } else {
                        self.concentric_regions(vec![region], params)
                    };
                    out.extend(paths.into_iter().map(|path| ThickPolyline {
                        width: vec![width as f64; 2 * (path.points.len() - 1)],
                        path,
                        endpoints: [false; 2],
                    }))
                }
                continue;
            }
            let regions = if internal { vec![surface.clone()] } else { self.regions(surface) };
            for region in regions {
                let spacing = if internal { flow.scaled_spacing(self.scale) } else { self.scale.scaled(self.spacing) };
                if spacing <= 0 {
                    continue;
                }
                let bbox = region.extents().size();
                let polygons = if internal {
                    region.paths().map(|p| Polygon::new(p.to_vec())).collect()
                } else {
                    offset(&region, spacing as f32 / 2., Join::MITER)
                };
                let settings = orca_arachne::WallParams {
                    min_bead_width: (0.85 * min_nozzle) as f32,
                    min_feature_size: (0.25 * min_nozzle) as f32,
                    wall_transition_length: if internal { 0.4 } else { min_nozzle as f32 },
                    wall_transition_filter_deviation: (0.25 * min_nozzle) as f32,
                    ..orca_arachne::WallParams::new(self.scale)
                };
                let generated = orca_arachne::WallToolPaths::generate(
                    &polygons,
                    [spacing; 2],
                    (bbox.x.max(bbox.y) / spacing + 1) as usize,
                    0,
                    layer_height,
                    &settings,
                    self.scale,
                )?;
                let mut walls: Vec<_> = generated
                    .toolpaths
                    .into_iter()
                    .flatten()
                    .filter(|w| w.junctions.len() > 1)
                    .map(|w| Wall { inset: w.inset, closed: w.closed, line: w.to_thick_polyline() })
                    .collect();
                if spiral {
                    out.extend(spiral::wall_spirals(
                        walls,
                        &region,
                        spacing as f64,
                        params.order == SurfaceFillOrder::Inward,
                    ));
                    continue;
                }
                let forced = !internal && params.order != SurfaceFillOrder::Default;
                if forced {
                    walls.sort_by_key(|w| {
                        if params.order == SurfaceFillOrder::Outward { usize::MAX - w.inset } else { w.inset }
                    })
                }
                let mut pos = Point::new(0, 0);
                for w in walls {
                    let mut line = w.line;
                    if w.closed {
                        // FillConcentricInternal pops the duplicated closing point before
                        // resolving nearest-point ties. Ordinary concentric keeps it.
                        let points = &line.path.points;
                        let n = points.len() - usize::from(internal && points.first() == points.last());
                        line.start_at_index(pos.nearest_point_index(&points[..n]).unwrap())
                    }
                    // Internal concentric starts every loop nearest the origin.
                    if !internal {
                        pos = *line.path.points.last().unwrap()
                    }
                    line.path.clip_end(self.loop_clipping as f64);
                    if line.path.is_valid() {
                        out.push(line)
                    }
                }
                if !forced {
                    reorder_by_shortest_traverse(&mut out)
                }
            }
        }
        Ok(out)
    }
    pub fn wall_extrusion(
        &self,
        lines: &[ThickPolyline],
        params: FillExtrusion,
        internal: bool,
    ) -> Result<Option<ExtrusionEntityCollection>, FlowError> {
        if lines.is_empty() {
            return Ok(None);
        }
        let flow = params.flow.with_spacing(self.spacing as f32)?;
        let mut entities = variable_width(lines, params.role, flow, self.scale)?;
        if internal && entities.is_empty() {
            return Ok(None);
        }
        if !internal
            && (!params.can_reverse
                || params.keep_fill_order
                || params.flow_calibration && params.role == ExtrusionRole::TopSolidInfill)
        {
            for e in &mut entities {
                e.prevent_reversal();
            }
        }
        Ok(Some(ExtrusionEntityCollection { entities, no_sort: true, ..Default::default() }))
    }
}
