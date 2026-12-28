//! Surface priority and clipping, Fill/Fill.cpp::group_fills.
use super::{Layer, PrintObject, PrintSettings, Result, rotation::RotationRandom};
use orca_config::enums::InfillPattern::{self, *};
use orca_config::enums::{AdaptiveInfillGradient as Gradient, AdaptiveInfillMode as Mode};
use orca_fill::{FillParams, SurfaceFillOrder};
use orca_geometry::*;
use orca_toolpath::{ExtrusionRole as Role, Flow, FlowRole};

#[derive(Clone)]
pub struct SurfaceFill {
    pub region_id: usize,
    pub region_ids: Vec<usize>,
    pub surface: Surface,
    pub expolygons: Vec<ExPolygon>,
    pub no_overlap: Vec<ExPolygon>,
    pub pattern: InfillPattern,
    pub angle: f32,
    pub fixed: bool,
    pub flow: Flow,
    pub spacing: f64,
    pub filament: i32,
    pub role: Role,
    pub params: FillParams,
    pub density_percent: f32,
    pub speed: f32,
    pub flow_ratio: f64,
    pub separated: bool,
    pub gyroid_optimized: bool,
    pub adaptive_mode: Mode,
    pub interior_density: f32,
    pub gradient: Gradient,
    pub lattice: [f32; 2],
    pub symmetric: bool,
    pub complete_top: bool,
    pub depths: [f32; 2],
    pub overhang: f32,
    pub center: orca_config::enums::CenterOfSurfacePattern,
}
impl SurfaceFill {
    fn priority(&self) -> [f64; 32] {
        let v = self.params;
        [
            -self.surface.bridge_angle,
            self.filament as f64,
            self.pattern as u32 as f64,
            self.spacing,
            self.angle as f64,
            self.fixed as u8 as f64,
            self.density_percent as f64,
            v.multiline as f64,
            v.anchor_length as f64,
            v.anchor_length_max as f64,
            self.flow.width as f64,
            self.flow.height as f64,
            self.flow.nozzle_diameter as f64,
            self.role.is_bridge() as u8 as f64,
            self.role as u32 as f64,
            self.speed as f64,
            self.flow_ratio,
            self.lattice[0] as f64,
            self.lattice[1] as f64,
            self.symmetric as u8 as f64,
            self.complete_top as u8 as f64,
            self.depths[1] as f64,
            self.depths[0] as f64,
            self.overhang as f64,
            self.gyroid_optimized as u8 as f64,
            self.adaptive_mode as u32 as f64,
            self.interior_density as f64,
            self.gradient as u32 as f64,
            v.smooth_factor,
            self.center as u32 as f64,
            self.separated as u8 as f64,
            v.order as u32 as f64,
        ]
    }
}
impl Layer {
    pub fn group_fills(&self, o: &PrintObject, p: &PrintSettings) -> Result<Vec<SurfaceFill>> {
        let mut random = RotationRandom::new();
        // These sticky fields belong to the parameter object reused across the upstream loop.
        let mut symmetric = false;
        let mut complete_top = false;
        let mut depths = [0.; 2];
        let mut order = SurfaceFillOrder::Default;
        let mut smooth_factor = 0.;
        let mut groups: Vec<SurfaceFill> = vec![];
        for (id, (lr, r)) in self.regions.iter().zip(&o.regions.all).enumerate() {
            let c = &r.config;
            for s in &lr.fill_surfaces.surfaces {
                let ty = s.surface_type;
                if ty == SurfaceType::InternalVoid {
                    continue;
                }
                match c.sparse_infill_pattern {
                    LockedZag => {
                        depths = [p.scale.scale(c.skin_infill_depth) as f32, p.scale.scale(c.infill_lock_depth) as f32];
                        symmetric = c.symmetric_infill_y_axis
                    }
                    CrossZag | ZigZag => symmetric = c.symmetric_infill_y_axis,
                    N3DHoneycomb => complete_top = c.infill_complete_top,
                    _ => (),
                }
                let bridge = self.id > 0 && ty.is_bridge();
                let fr = if ty.is_top() {
                    FlowRole::TopSolidInfill
                } else if ty.is_solid() {
                    FlowRole::SolidInfill
                } else {
                    FlowRole::Infill
                };
                let (pattern, density, role) = if bridge {
                    let pattern = if matches!(c.top_surface_pattern, Monotonic | MonotonicLine) {
                        Monotonic
                    } else {
                        Rectilinear
                    };
                    (
                        pattern,
                        100.,
                        if ty == SurfaceType::InternalBridge { Role::InternalBridgeInfill } else { Role::BridgeInfill },
                    )
                } else if ty.is_top() {
                    (c.top_surface_pattern, c.top_surface_density, Role::TopSolidInfill)
                } else if ty.is_bottom() {
                    (c.bottom_surface_pattern, c.bottom_surface_density, Role::BottomSurface)
                } else if ty.is_solid() {
                    (c.internal_solid_infill_pattern, 100., Role::SolidInfill)
                } else {
                    (c.sparse_infill_pattern, c.sparse_infill_density, Role::InternalInfill)
                };
                if density <= 0. && role != Role::BottomSurface {
                    continue;
                }
                let sparse = role == Role::InternalInfill;
                let filament = match role {
                    Role::BottomSurface => c.bottom_surface_filament_id,
                    Role::TopSolidInfill => c.top_surface_filament_id,
                    Role::SolidInfill => c.internal_solid_filament_id,
                    _ => r.filament(fr).unwrap(),
                };
                let (direction, template, fixed) = if sparse {
                    (c.infill_direction, c.sparse_infill_rotate_template.as_str(), false)
                } else if ty.is_top() && c.top_layer_direction >= 0. {
                    (c.top_layer_direction, "", true)
                } else if ty.is_bottom() && c.bottom_layer_direction >= 0. {
                    (c.bottom_layer_direction, "", true)
                } else {
                    (c.solid_infill_direction, c.solid_infill_rotate_template.as_str(), false)
                };
                let mut angle = random.angle(o, p, self.id, direction, template) as f32;
                if c.align_infill_direction_to_model {
                    let m = o.trafo.matrix;
                    angle += (m[1][0] as f32).atan2(m[0][0] as f32)
                }
                let mut flow = r.flow(
                    p,
                    &o.config,
                    fr,
                    if bridge || s.thickness == -1. { self.height } else { s.thickness },
                    self.id == 0,
                )?;
                if bridge {
                    let thick = if ty == SurfaceType::InternalBridge {
                        o.config.thick_internal_bridges
                    } else {
                        o.config.thick_bridges
                    };
                    let nozzle = flow.nozzle_diameter;
                    let width = c.bridge_line_width.abs_value(nozzle as f64) as f32;
                    if thick {
                        let mut d = if width > 0. { width } else { nozzle };
                        if c.bridge_flow > 0. {
                            d *= c.bridge_flow.sqrt() as f32
                        }
                        flow = Flow::bridging_flow(d, nozzle);
                    } else {
                        if width > 0. {
                            flow = Flow::new(width, flow.height, nozzle)?
                        }
                        flow = flow.with_flow_ratio(c.bridge_flow)?;
                    }
                }
                let spacing = if sparse {
                    r.flow(p, &o.config, FlowRole::Infill, o.config.layer_height, false)?.spacing
                } else {
                    flow.spacing
                } as f64;
                let multiline = if sparse { c.fill_multiline } else { 1 };
                let smooth = sparse
                    && (matches!(
                        pattern,
                        HilbertCurve | OctagramSpiral | Lightning | Honeycomb | N3DHoneycomb | Concentric | CrossHatch
                    ) || multiline > 1 && matches!(pattern, Grid | Triangles | Stars | Cubic));
                let anchor = |v: f64, percent: bool| {
                    if !sparse {
                        1000.
                    } else if percent {
                        (v as f32 as f64 * 0.01 * spacing) as f32
                    } else {
                        v as f32
                    }
                };
                let max = anchor(c.infill_anchor_max.value, c.infill_anchor_max.percent);
                if matches!(pattern, Concentric | SpiralInset | ArchimedeanChords | OctagramSpiral) {
                    order = match role {
                        Role::TopSolidInfill => c.top_surface_fill_order,
                        Role::BottomSurface => c.bottom_surface_fill_order,
                        _ => order,
                    }
                }
                if smooth {
                    smooth_factor = 0.01 * c.sparse_infill_smooth_factor
                }
                let adaptive_mode = if sparse && matches!(pattern, Gyroid | TpmsD | TpmsFk) {
                    c.adaptive_infill_mode
                } else {
                    Mode::Disabled
                };
                let adaptive = adaptive_mode != Mode::Disabled;
                let separated = c.separated_infills
                    && !matches!(
                        pattern,
                        AdaptiveCubic
                            | SupportCubic
                            | Lightning
                            | Concentric
                            | SpiralInset
                            | SupportBase
                            | ConcentricInternal
                    )
                    && !matches!(role, Role::TopSolidInfill | Role::BottomSurface);
                let idx = p.config.filament_map.get(filament as usize).map_or(0, |v| (v - 1) as usize);
                let get = |v: &[f64]| v.get(idx).or(v.first()).copied().unwrap_or(0.);
                let speed = match role {
                    Role::BridgeInfill => get(&c.bridge_speed),
                    Role::InternalBridgeInfill => c
                        .internal_bridge_speed
                        .get(idx)
                        .or(c.internal_bridge_speed.first())
                        .map_or(0., |v| v.abs_value(get(&c.bridge_speed))),
                    Role::InternalInfill => get(&c.sparse_infill_speed),
                    Role::TopSolidInfill => get(&c.top_surface_speed),
                    Role::SolidInfill => get(&c.internal_solid_infill_speed),
                    _ => 0.,
                } as f32;
                let params = FillParams {
                    density: (0.01 * density as f32 as f64) as f32,
                    anchor_length: anchor(c.infill_anchor.value, c.infill_anchor.percent).min(max),
                    anchor_length_max: max,
                    dont_sort: false,
                    multiline,
                    order,
                    dont_adjust: false,
                    smooth_factor,
                    resolution: p.config.resolution,
                };
                let mut surface = s.clone();
                surface.bridge_angle = s.bridge_angle as f32 as f64;
                let poly = std::mem::take(&mut surface.expolygon);
                let mut group = SurfaceFill {
                    region_id: id,
                    region_ids: vec![id],
                    surface,
                    expolygons: vec![],
                    no_overlap: vec![],
                    pattern,
                    angle,
                    fixed: fixed || !template.is_empty(),
                    flow,
                    spacing,
                    filament,
                    role,
                    params,
                    density_percent: density as f32,
                    speed,
                    flow_ratio: if sparse && o.config.set_other_flow_ratios { c.sparse_infill_flow_ratio } else { 1. },
                    separated,
                    gyroid_optimized: pattern == Gyroid && c.gyroid_optimized && !adaptive,
                    adaptive_mode,
                    interior_density: if adaptive { (c.adaptive_infill_interior_density as f32).max(1.) } else { 0. },
                    gradient: if adaptive { c.adaptive_infill_gradient } else { Gradient::Linear },
                    lattice: [c.lateral_lattice_angle_1 as f32, c.lateral_lattice_angle_2 as f32],
                    symmetric,
                    complete_top,
                    depths,
                    overhang: c.infill_overhang_angle as f32,
                    center: c.center_of_surface_pattern,
                };
                let key = group.priority();
                match groups.binary_search_by(|a| a.priority().partial_cmp(&key).unwrap_or(std::cmp::Ordering::Equal)) {
                    Ok(i) => {
                        let g = &mut groups[i];
                        g.expolygons.push(poly);
                        if !g.region_ids.contains(&id) {
                            g.region_ids.push(id);
                            g.no_overlap.extend_from_slice(&lr.fill_no_overlap_expolygons);
                            g.no_overlap = union_ex(&g.no_overlap);
                        }
                    }
                    Err(i) => {
                        group.expolygons.push(poly);
                        group.no_overlap.clone_from(&lr.fill_no_overlap_expolygons);
                        groups.insert(i, group);
                    }
                }
            }
        }
        let mut all = Vec::new();
        for g in &mut groups {
            let original = std::mem::take(&mut g.expolygons);
            g.expolygons = if !all.is_empty() {
                diff_ex_with(&original, &all, Safety::Offset)
            } else if original.len() > 1 {
                union_safety_offset_ex(&original)
            } else {
                original.clone()
            };
            all.extend(original);
        }
        if o.config.detect_narrow_internal_solid_infill {
            for i in 0..groups.len() {
                let g = &mut groups[i];
                if g.surface.surface_type != SurfaceType::InternalSolid {
                    continue;
                }
                let (normal, narrow) = super::narrow::split_solid_surface(self.id, g, p.scale);
                if narrow.is_empty() {
                    continue;
                }
                if normal.is_empty() {
                    g.pattern = ConcentricInternal
                } else {
                    g.expolygons = normal;
                    let mut extra = g.clone();
                    extra.pattern = ConcentricInternal;
                    extra.expolygons = narrow;
                    extra.surface = Surface {
                        surface_type: SurfaceType::InternalSolid,
                        thickness: g.surface.thickness,
                        ..Default::default()
                    };
                    groups.push(extra);
                }
            }
        }
        Ok(groups)
    }
}

#[derive(Default)]
pub(super) struct LockRegionParam {
    densities: Vec<(f32, Vec<ExPolygon>)>,
    flows: Vec<(Flow, Vec<ExPolygon>)>,
}
impl LockRegionParam {
    pub fn regions(&self) -> orca_fill::LockedRegions<'_> {
        orca_fill::LockedRegions { densities: &self.densities, flows: &self.flows }
    }
    fn append(&mut self, flow: Flow, density: f32, e: &ExPolygon) -> Result<()> {
        let rate = flow.mm3_per_mm()?;
        let i = match self.flows.binary_search_by(|v| v.0.mm3_per_mm().expect("validated flow").total_cmp(&rate)) {
            Ok(i) => i,
            Err(i) => {
                self.flows.insert(i, (flow, vec![]));
                i
            }
        };
        self.flows[i].1.push(e.clone());
        let i = match self.densities.binary_search_by(|v| v.0.total_cmp(&density)) {
            Ok(i) => i,
            Err(i) => {
                self.densities.insert(i, (density, vec![]));
                i
            }
        };
        self.densities[i].1.push(e.clone());
        Ok(())
    }
}

impl Layer {
    pub(super) fn lock_regions(&self, o: &PrintObject, p: &PrintSettings) -> Result<[LockRegionParam; 2]> {
        let mut sets = [LockRegionParam::default(), LockRegionParam::default()];
        for (lr, r) in self.regions.iter().zip(&o.regions.all) {
            let c = &r.config;
            if c.sparse_infill_pattern != LockedZag || c.sparse_infill_density <= 0. {
                continue;
            }
            let nozzle = p
                .config
                .nozzle_diameter_for_filament(c.sparse_infill_filament_id, p.is_bbl_printer)
                .ok_or(orca_toolpath::FlowError::Missing("locked infill nozzle"))?;
            for s in &lr.fill_surfaces.surfaces {
                if s.surface_type.is_solid() || s.surface_type == SurfaceType::InternalVoid {
                    continue;
                }
                let height = if s.thickness == -1. { self.height } else { s.thickness };
                for (set, (width, density)) in sets.iter_mut().zip([
                    (c.skeleton_infill_line_width, c.skeleton_infill_density),
                    (c.skin_infill_line_width, c.skin_infill_density),
                ]) {
                    let flow = Flow::new_from_config_width(FlowRole::Infill, width, nozzle as f32, height as f32)?;
                    set.append(flow, (0.01 * density) as f32, &s.expolygon)?;
                }
            }
        }
        Ok(sets)
    }
}
