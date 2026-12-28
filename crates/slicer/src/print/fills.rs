//! Layer-level infill selection from Fill/Fill.cpp.
use super::{Layer, PrintObject, PrintSettings, Result};
use orca_config::enums::{AdaptiveInfillMode as Mode, InfillPattern::*};
use orca_fill::{
    AdaptiveInfillField, AdaptiveTpms, Equation, FieldSlice, Fill, HoneycombLayer, PlanePath, SweepLayer,
    adaptive::Octree, lightning,
};
use orca_geometry::*;
use orca_toolpath::{Flow, FlowRole};

#[derive(Default)]
pub struct InfillData {
    pub fields: Vec<(Mode, AdaptiveInfillField)>,
    pub lightning: Vec<lightning::Layer>,
    pub octrees: Vec<Vec<(Option<usize>, std::sync::Arc<Octree>)>>,
}

impl PrintObject {
    /// What the infill of a layer needs to know about the whole object, except for lightning infill. `bridges` are
    /// solid surfaces with their layers that need more support from below.
    pub fn prepare_infill_data(&self, p: &PrintSettings, bridges: &[(&Surface, &Layer)]) -> InfillData {
        let mut data = InfillData::default();
        self.prepare_adaptive_infill_data(p, bridges, &mut data);
        let scale = p.scale;
        for r in &self.regions.all {
            let c = &r.config;
            let mode = c.adaptive_infill_mode;
            if matches!(c.sparse_infill_pattern, Gyroid | TpmsD | TpmsFk)
                && c.sparse_infill_density > 0.
                && c.sparse_infill_density < 100.
                && mode != Mode::Disabled
                && !data.fields.iter().any(|x| x.0 == mode)
            {
                let mut bounds = BoundingBox::default();
                let slices: Vec<_> = self
                    .layers
                    .iter()
                    .map(|l| {
                        for e in &l.lslices {
                            bounds.merge_box(e.extents())
                        }
                        FieldSlice { bottom: l.print_z - l.height, top: l.print_z, regions: &l.lslices }
                    })
                    .collect();
                if bounds.defined {
                    let f = AdaptiveInfillField::new(&slices, bounds, mode, scale);
                    if !f.is_empty() {
                        data.fields.push((mode, f))
                    }
                }
            }
        }
        data
    }

    /// The trees below the sparse infill of all layers.
    pub fn prepare_lightning_infill(&self, p: &PrintSettings) -> Vec<lightning::Layer> {
        let scale = p.scale;
        if self
            .regions
            .all
            .iter()
            .any(|r| r.config.sparse_infill_pattern == Lightning && r.config.sparse_infill_density > 0.)
        {
            let c = &self.regions.all[0].config;
            let nozzle = p.config.nozzle_diameter.iter().copied().fold(0., f64::max);
            let mut w = c.sparse_infill_line_width.abs_value(nozzle);
            if scale.scale(w) < EPSILON {
                w = self.config.line_width.abs_value(nozzle);
                if w < EPSILON {
                    w = Flow::auto_extrusion_width(FlowRole::Infill, nozzle as f32) as f64
                }
            }
            let distance = |angle: f64| {
                (scale.scale(self.config.layer_height) * (angle * std::f64::consts::PI / 180.).tan()) as Coord
            };
            let settings = lightning::Settings {
                radius: ((scale.scaled_f32(w as f32) * 100 * c.fill_multiline as Coord) as f64
                    / c.sparse_infill_density) as Coord,
                wall: distance(c.lightning_overhang_angle),
                prune: distance(c.lightning_prune_angle),
                straighten: distance(c.lightning_straightening_angle),
                scale,
            };
            let slices: Vec<_> = self
                .layers
                .iter()
                .map(|l| {
                    l.regions
                        .iter()
                        .flat_map(|r| &r.fill_surfaces.surfaces)
                        .filter(|s| matches!(s.surface_type, SurfaceType::Internal | SurfaceType::InternalVoid))
                        .flat_map(|s| s.expolygon.contours().cloned())
                        .collect()
                })
                .collect();
            return lightning::generate(&slices, settings);
        }
        vec![]
    }
}

impl Layer {
    pub fn infill_body(&self, e: &ExPolygon) -> Option<usize> {
        let mut best = 0.;
        let mut body = None;
        for ((s, &id), b) in self.lslices.iter().zip(&self.lslices_separated_component_ids).zip(&self.lslices_bboxes) {
            if b.overlap(e.extents()) {
                let area = intersection_ex(s, e).iter().map(|e| e.area()).sum::<f64>();
                if area > best {
                    best = area;
                    body = Some(id)
                }
            }
        }
        body
    }

    pub fn generate_sparse_infill_polylines_for_anchoring(
        &self,
        o: &PrintObject,
        p: &PrintSettings,
        data: &InfillData,
    ) -> Result<Vec<Polyline>> {
        let mut out = vec![];
        let scale = p.scale;
        let layer = self.id - o.layers[0].id;
        let z = self.print_z;
        let half = Point::new(o.size[0] / 2, o.size[1] / 2);
        let object_box = BoundingBox::new(Point::new(-half.x, -half.y), half);
        for group in self.group_fills(o, p)? {
            let first = &group.surface;
            let pattern = group.pattern;
            if first.surface_type != SurfaceType::Internal || matches!(pattern, SupportBase | ConcentricInternal) {
                continue;
            }
            let id = group.region_id;
            let c = &o.regions.all[id].config;
            let (spacing, angle, flow, params, regions) =
                (group.spacing, group.angle, group.flow, group.params, group.expolygons);
            let thickness_layers = usize::from(first.thickness_layers.max(1));
            let index = if group.fixed || c.zaa_enabled && c.zaa_dont_alternate_fill_direction {
                0
            } else {
                layer / thickness_layers
            };
            for e in &regions {
                let body = if c.separated_infills || matches!(pattern, AdaptiveCubic | SupportCubic) {
                    self.infill_body(e)
                } else {
                    None
                };
                let bounds = body.map_or(object_box, |b| o.separated_body_bboxes[b]);
                let origin = bounds.center();
                let mut f = Fill {
                    spacing,
                    overlap: 0.,
                    loop_clipping: scale.scaled(c.seam_gap.abs_value(flow.nozzle_diameter as f64)),
                    scale,
                };
                let field = data.fields.iter().find(|x| x.0 == c.adaptive_infill_mode);
                let lines = match pattern {
                    SupportBase | ConcentricInternal => continue,
                    AdaptiveCubic | SupportCubic => {
                        let Some(trees) = data.octrees.get(id) else { continue };
                        let Some((_, tree)) =
                            trees.iter().find(|x| x.0 == body).or_else(|| trees.iter().find(|x| x.0.is_none()))
                        else {
                            continue;
                        };
                        f.adaptive_cubic(e, params, tree, z, layer, thickness_layers)
                    }
                    Lightning => {
                        let Some(t) = data.lightning.get(layer) else { continue };
                        f.lightning(e, params, t)
                    }
                    Concentric => f.concentric(e, params),
                    SpiralInset => f.spiral_inset(e, params),
                    Line => f.line(e, params, angle, index, origin),
                    Honeycomb => f.honeycomb(e, params, angle, index, origin),
                    N3DHoneycomb => f.honeycomb_3d(
                        e,
                        params,
                        angle,
                        HoneycombLayer { z, height: self.height, thickness_layers, complete_top: false },
                        origin,
                    ),
                    CrossHatch => f.cross_hatch(e, params, angle, z, origin),
                    Gyroid | TpmsD | TpmsFk if field.is_some() => f.adaptive_tpms(
                        e,
                        params,
                        AdaptiveTpms {
                            field: &field.unwrap().1,
                            equation: match pattern {
                                Gyroid => Equation::Gyroid,
                                TpmsD => Equation::SchwarzD,
                                _ => Equation::FischerKoch,
                            },
                            origin,
                            angle,
                            z,
                            height: self.height,
                            interior: (0.01 * c.adaptive_infill_interior_density.max(1.)) as f32,
                            gradient: c.adaptive_infill_gradient,
                        },
                    ),
                    Gyroid if c.gyroid_optimized => f.gyroid_optimized(e, params, angle, z, origin, self.height),
                    Gyroid => f.gyroid(e, params, angle, z, origin),
                    TpmsD => f.tpms_d(e, params, angle, z, origin),
                    TpmsFk => f.tpms_fk(e, params, angle, z, origin),
                    HilbertCurve | ArchimedeanChords | OctagramSpiral => f.plane_path(
                        e,
                        params,
                        match pattern {
                            HilbertCurve => PlanePath::HilbertCurve,
                            ArchimedeanChords => PlanePath::ArchimedeanChords,
                            _ => PlanePath::OctagramSpiral,
                        },
                        angle,
                        Some(bounds),
                    ),
                    _ => f.rectilinear(
                        e,
                        params,
                        SweepLayer {
                            pattern,
                            angle,
                            layer: if matches!(pattern, Grid | LateralLattice | LateralHoneycomb) {
                                layer
                            } else {
                                index
                            },
                            z,
                            bounds,
                            lattice_angles: [c.lateral_lattice_angle_1, c.lateral_lattice_angle_2],
                            overhang_angle: c.infill_overhang_angle as f32,
                            link_max_length: 0,
                            horizontal_move: 0.,
                            symmetry_axis: None,
                        },
                    ),
                };
                out.extend(lines);
            }
        }
        Ok(out)
    }
}
