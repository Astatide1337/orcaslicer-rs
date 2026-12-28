//! Surface priority and clipping, Fill/Fill.cpp::group_fills.
use super::{Layer, PrintObject, PrintSettings, Result, calculate_infill_rotation_angle};
use orca_config::enums::InfillPattern::{self, *};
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
}
impl SurfaceFill {
    fn priority(&self) -> [f64; 15] {
        let v = self.params;
        [
            -self.surface.bridge_angle,
            self.filament as f64,
            self.pattern as u32 as f64,
            self.spacing,
            self.angle as f64,
            self.fixed as u8 as f64,
            v.density as f64,
            v.multiline as f64,
            v.anchor_length as f64,
            v.anchor_length_max as f64,
            self.flow.width as f64,
            self.flow.height as f64,
            self.flow.nozzle_diameter as f64,
            self.role as u32 as f64,
            v.smooth_factor,
        ]
    }
}
impl Layer {
    pub fn group_fills(&self, o: &PrintObject, p: &PrintSettings) -> Result<Vec<SurfaceFill>> {
        let mut groups: Vec<SurfaceFill> = vec![];
        for (id, (lr, r)) in self.regions.iter().zip(&o.regions.all).enumerate() {
            let c = &r.config;
            for s in &lr.fill_surfaces.surfaces {
                let ty = s.surface_type;
                if ty == SurfaceType::InternalVoid {
                    continue;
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
                let mut angle = calculate_infill_rotation_angle(o, p, self.id, direction, template) as f32;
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
                let order = if matches!(pattern, Concentric | SpiralInset | ArchimedeanChords | OctagramSpiral) {
                    match role {
                        Role::TopSolidInfill => c.top_surface_fill_order,
                        Role::BottomSurface => c.bottom_surface_fill_order,
                        _ => SurfaceFillOrder::Default,
                    }
                } else {
                    SurfaceFillOrder::Default
                };
                let params = FillParams {
                    density: (0.01 * density as f32 as f64) as f32,
                    anchor_length: anchor(c.infill_anchor.value, c.infill_anchor.percent).min(max),
                    anchor_length_max: max,
                    dont_sort: false,
                    multiline,
                    order,
                    dont_adjust: false,
                    smooth_factor: if smooth { 0.01 * c.sparse_infill_smooth_factor } else { 0. },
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
