//! Layer-level infill selection from Fill/Fill.cpp.
use super::{Layer, PrintObject, PrintSettings, Result};
use orca_config::enums::CenterOfSurfacePattern as Center;
use orca_config::enums::{AdaptiveInfillMode as Mode, InfillPattern::*};
use orca_fill::{
    AdaptiveInfillField, AdaptiveTpms, Equation, FieldSlice, Fill, HoneycombLayer, PlaneBounds, PlanePath, SweepLayer,
    adaptive::Octree, lightning,
};
use orca_fill::{FillExtrusion, GapFill, Pattern, SurfaceFillOrder, WallPattern};
use orca_geometry::*;
use orca_toolpath::{
    ExtrusionEntity as Entity, ExtrusionEntityCollection as Collection, ExtrusionRole as Role, Flow, FlowRole,
};

#[derive(Default)]
pub struct InfillData {
    pub fields: Vec<(Mode, AdaptiveInfillField)>,
    pub lightning: Vec<lightning::Layer>,
    pub octrees: Vec<Vec<(Option<usize>, std::sync::Arc<Octree>)>>,
}

impl PrintObject {
    pub fn prepare_adaptive_infill_fields(&self, p: &PrintSettings) -> Vec<(Mode, AdaptiveInfillField)> {
        let scale = p.scale;
        let mut fields = vec![];
        for r in &self.regions.all {
            let c = &r.config;
            let mode = c.adaptive_infill_mode;
            if matches!(c.sparse_infill_pattern, Gyroid | TpmsD | TpmsFk)
                && c.sparse_infill_density > 0.
                && c.sparse_infill_density < 100.
                && mode != Mode::Disabled
                && !fields.iter().any(|(m, _)| *m == mode)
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
                        fields.push((mode, f))
                    }
                }
            }
        }
        fields
    }

    pub fn prepare_lightning_infill_data(&self, p: &PrintSettings) -> Vec<lightning::Layer> {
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
            lightning::generate(&slices, settings)
        } else {
            vec![]
        }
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
        Ok(self.generate(o, p, data, true)?.0)
    }

    /// One output collection per region, including thin fills. Append the collections
    /// from make_ironing after these when ironing is active.
    pub fn make_fills(&self, o: &PrintObject, p: &PrintSettings, data: &InfillData) -> Result<Vec<Collection>> {
        let mut fills = self.generate(o, p, data, false)?.1;
        for (lr, out) in self.regions.iter().zip(&mut fills) {
            for thin in &lr.thin_fills.entities {
                out.entities.push(Entity::Collection(Collection { entities: vec![thin.clone()], ..Default::default() }))
            }
        }
        Ok(fills)
    }

    fn generate(
        &self,
        o: &PrintObject,
        p: &PrintSettings,
        data: &InfillData,
        anchors: bool,
    ) -> Result<(Vec<Polyline>, Vec<Collection>)> {
        let mut out = vec![];
        let mut fills = vec![Collection::default(); self.regions.len()];
        let scale = p.scale;
        let layer = if anchors { self.id - o.layers[0].id } else { self.id };
        let z = self.print_z;
        let half = Point::new(o.size[0] / 2, o.size[1] / 2);
        let object_box = BoundingBox::new(Point::new(-half.x, -half.y), half);
        let locks = self.lock_regions(o, p)?;
        for group in self.group_fills(o, p)? {
            let first = &group.surface;
            let pattern = group.pattern;
            if anchors
                && (first.surface_type != SurfaceType::Internal || matches!(pattern, SupportBase | ConcentricInternal))
            {
                continue;
            }
            let id = group.region_id;
            let c = &o.regions.all[id].config;
            let (spacing, mut angle, flow, mut params, regions) =
                (group.spacing, group.angle, group.flow, group.params, group.expolygons);
            let thickness_layers = usize::from(first.thickness_layers.max(1));
            let role = group.role;
            let outside = matches!(role, Role::TopSolidInfill | Role::BottomSurface);
            let per_model = outside
                && c.center_of_surface_pattern == Center::EachModel
                && matches!(pattern, ArchimedeanChords | OctagramSpiral);
            if role.is_bridge() {
                params.dont_adjust = true;
                params.density = if first.surface_type.is_external() {
                    c.bridge_density * 0.01
                } else {
                    o.config.internal_bridge_density * 0.01
                } as f32;
            }
            let elephant = o.config.elefant_foot_compensation_layers as usize;
            if first.surface_type == SurfaceType::InternalSolid && layer > 0 && layer <= elephant {
                let density = (o.config.elefant_foot_layers_density * 0.01) as f32;
                params.density = 1. - (1. - density) * (elephant - layer + 1) as f32 / elephant as f32;
            }
            if first.bridge_angle >= 0. {
                angle = first.bridge_angle as f32;
            }
            let index =
                if first.bridge_angle >= 0. || group.fixed || c.zaa_enabled && c.zaa_dont_alternate_fill_direction {
                    0
                } else {
                    layer / thickness_layers
                };
            for e in &regions {
                let body = if per_model || group.separated || matches!(pattern, AdaptiveCubic | SupportCubic) {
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
                let extrusion = FillExtrusion {
                    flow,
                    role,
                    using_internal_flow: role == Role::InternalInfill,
                    can_reverse: pattern != Grid,
                    no_sort: pattern.no_sort(),
                    keep_fill_order: params.order != SurfaceFillOrder::Default,
                    flow_calibration: o.config.calib_flowrate_topinfill_special_order,
                };
                let no_overlap = if anchors {
                    vec![]
                } else {
                    let mut bbox = e.extents();
                    bbox.offset(scale.scaled_epsilon());
                    intersection_ex_with(&clip_all_to_bbox(&group.no_overlap, bbox, false), e, Safety::Offset)
                };
                let symmetry = (!anchors && matches!(pattern, ZigZag | CrossZag | LockedZag) && group.symmetric)
                    .then_some(origin.x);
                let mut reflected;
                let e = if let Some(x) = symmetry {
                    reflected = e.clone();
                    reflected.symmetric_y(x);
                    &reflected
                } else {
                    e
                };
                let sweep = SweepLayer {
                    pattern,
                    angle,
                    layer: if params.multiline > 1 && matches!(pattern, Grid | Triangles | Stars | Cubic) {
                        layer / thickness_layers
                    } else if matches!(pattern, Grid | LateralLattice | LateralHoneycomb) {
                        layer
                    } else {
                        index
                    },
                    z,
                    bounds,
                    lattice_angles: group.lattice.map(f64::from),
                    overhang_angle: group.overhang,
                    link_max_length: 0,
                    horizontal_move: if !anchors && matches!(pattern, CrossZag | LockedZag) {
                        (scale.scale(c.infill_shift_step) * (layer / 2) as f64) as f32
                            * if layer % 2 == 0 { -1. } else { 1. }
                    } else {
                        0.
                    },
                    symmetry_axis: symmetry,
                };
                let gaps = || GapFill {
                    target: o.config.gap_fill_target,
                    internal_solid: first.surface_type == SurfaceType::InternalSolid,
                    no_overlap: &no_overlap,
                    filter_length: c.filter_out_gap_fill,
                    density: params.density,
                    role,
                    flow,
                };
                if !anchors && matches!(pattern, Concentric | ConcentricInternal | SpiralInset) {
                    let internal = pattern == ConcentricInternal;
                    let walls = if internal {
                        WallPattern::ConcentricInternal
                    } else if pattern == Concentric {
                        WallPattern::Concentric
                    } else {
                        WallPattern::SpiralInset
                    };
                    let nozzle = p.config.nozzle_diameter.iter().copied().fold(f64::MAX, f64::min);
                    let thick = f
                        .concentric_arachne(
                            if internal { &no_overlap } else { std::slice::from_ref(e) },
                            walls,
                            params,
                            flow,
                            [nozzle, self.height],
                        )
                        .map_err(|e| super::Error::Slicing(format!("{e:?}")))?;
                    if let Some(mut paths) = f.wall_extrusion(&thick, extrusion, internal)? {
                        if !internal {
                            f.fill_gaps(&mut paths, gaps()).map_err(|e| super::Error::Slicing(format!("{e:?}")))?;
                        }
                        fills[id].entities.push(Entity::Collection(paths))
                    }
                    continue;
                }
                if !anchors && pattern == LockedZag {
                    let lines = f.locked_zag(e, params, sweep, group.depths, [locks[0].regions(), locks[1].regions()]);
                    if let Some(paths) = f.locked_extrusion(lines, extrusion)? {
                        fills[id].entities.push(Entity::Collection(paths))
                    }
                    continue;
                }
                let field = data.fields.iter().find(|x| x.0 == group.adaptive_mode);
                let lines = match pattern {
                    SupportBase => f.support_base(e, params, angle, origin),
                    ConcentricInternal => continue,
                    AdaptiveCubic | SupportCubic => {
                        let Some(trees) = data.octrees.get(id) else { continue };
                        // A body without a tree uses that of the object, or any body's when the object has none.
                        let find = |body| trees.iter().find(|x| x.0 == body);
                        let Some((_, tree)) = find(body).or_else(|| find(None)).or(trees.first()) else { continue };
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
                        HoneycombLayer {
                            z,
                            height: self.height,
                            thickness_layers,
                            complete_top: !anchors && group.complete_top,
                        },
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
                            interior: (0.01 * group.interior_density as f64) as f32,
                            gradient: group.gradient,
                        },
                    ),
                    Gyroid if group.gyroid_optimized => f.gyroid_optimized(e, params, angle, z, origin, self.height),
                    Gyroid => f.gyroid(e, params, angle, z, origin),
                    TpmsD => f.tpms_d(e, params, angle, z, origin),
                    TpmsFk => f.tpms_fk(e, params, angle, z, origin),
                    HilbertCurve | ArchimedeanChords | OctagramSpiral => f.plane_path_centered(
                        e,
                        params,
                        match pattern {
                            HilbertCurve => PlanePath::HilbertCurve,
                            ArchimedeanChords => PlanePath::ArchimedeanChords,
                            _ => PlanePath::OctagramSpiral,
                        },
                        angle,
                        if role == Role::InternalInfill {
                            PlaneBounds::Sparse(bounds)
                        } else if !outside {
                            PlaneBounds::Surface
                        } else {
                            match group.center {
                                Center::EachSurface => PlaneBounds::Surface,
                                Center::EachModel => PlaneBounds::Model(bounds),
                                Center::EachAssembly => PlaneBounds::Assembly(bounds),
                            }
                        },
                        role == Role::TopSolidInfill && extrusion.flow_calibration,
                    ),
                    _ if anchors => f.rectilinear_anchors(e, params, sweep),
                    _ => f.rectilinear(e, params, sweep),
                };
                if anchors {
                    out.extend(lines)
                } else if let Some(mut paths) = f.extrusion(lines, extrusion)? {
                    f.fill_gaps(&mut paths, gaps()).map_err(|e| super::Error::Slicing(format!("{e:?}")))?;
                    fills[id].entities.push(Entity::Collection(paths))
                }
            }
        }
        Ok((out, fills))
    }
}
