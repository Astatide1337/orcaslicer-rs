//! Layer::make_ironing, Fill/Fill.cpp.
use super::{Layer, PrintObject, PrintSettings, Result, rotation::RotationRandom};
use orca_clipper2::libstdcxx_sort::sort_by;
use orca_config::{
    enums::{
        InfillPattern::{self, *},
        IroningType::*,
    },
    option::get_at,
    static_config::PrintRegionConfig,
};
use orca_fill::{Fill, FillParams, SurfaceFillOrder, SweepLayer};
use orca_geometry::*;
use orca_toolpath::{ExtrusionAttributes, ExtrusionEntity, ExtrusionEntityCollection, ExtrusionRole, Flow};

#[derive(Clone, PartialEq)]
struct Ironing {
    filament: i32,
    spacing: f64,
    height: f64,
    speed: f64,
    angle: f64,
    fixed: bool,
    inset: f64,
    pattern: InfillPattern,
}
impl Layer {
    pub fn choose_ironing_extruder(c: &PrintRegionConfig, spiral: bool, topmost: bool) -> Option<i32> {
        (c.ironing_type == AllSolid
            || ((c.top_shell_layers > 0 || spiral && c.bottom_shell_layers > 1)
                && (c.ironing_type == TopSurfaces || c.ironing_type == TopmostOnly && topmost)))
            .then_some(c.top_surface_filament_id)
    }
    pub fn make_ironing(&self, o: &PrintObject, p: &PrintSettings) -> Result<Vec<ExtrusionEntityCollection>> {
        let mut random = RotationRandom::new();
        let mut out = vec![ExtrusionEntityCollection::default(); self.regions.len()];
        let spiral = p.config.spiral_mode;
        let scale = p.scale;
        let mut by_extruder = vec![];
        for (i, (lr, r)) in self.regions.iter().zip(&o.regions.all).enumerate() {
            if lr.slices.surfaces.is_empty() {
                continue;
            }
            let c = &r.config;
            let Some(filament) =
                Self::choose_ironing_extruder(c, spiral, o.layers.last().is_some_and(|l| l.id == self.id))
            else {
                continue;
            };
            let value = |v: &[f64], fallback: f64| {
                let own = if v.is_empty() { f64::NAN } else { *get_at(v, filament.wrapping_sub(1) as usize) };
                if own.is_nan() { fallback } else { own }
            };
            let top = c.top_layer_direction >= 0.;
            let base = if top {
                std::f64::consts::PI * c.top_layer_direction / 180.
            } else {
                random.angle(o, p, self.id, c.solid_infill_direction, &c.solid_infill_rotate_template)
            };
            let mut angle =
                if c.ironing_angle_fixed { 0. } else { base } + c.ironing_angle * std::f64::consts::PI / 180.;
            if c.align_infill_direction_to_model {
                let m = o.trafo.matrix;
                angle += m[1][0].atan2(m[0][0])
            }
            by_extruder.push((
                i,
                Ironing {
                    filament,
                    spacing: value(&c.filament_ironing_spacing, c.ironing_spacing).max(0.05),
                    height: o.config.layer_height * 0.01 * value(&c.filament_ironing_flow, c.ironing_flow),
                    speed: value(&c.filament_ironing_speed, c.ironing_speed),
                    angle,
                    fixed: c.ironing_angle_fixed || top || !c.solid_infill_rotate_template.is_empty(),
                    inset: value(&c.filament_ironing_inset, c.ironing_inset),
                    pattern: c.ironing_pattern,
                },
            ));
        }
        let key = |a: &Ironing| (a.filament, a.spacing, a.height, a.speed, a.angle, a.fixed, a.inset);
        // The first of several equal regions gets the paths.
        sort_by(&mut by_extruder, |a, b| key(&a.1).partial_cmp(&key(&b.1)).unwrap_or(std::cmp::Ordering::Equal));
        let mut previous = Rectilinear;
        for batch in by_extruder.chunk_by(|a, b| a.1 == b.1) {
            let (id, ir) = &batch[0];
            let c = &o.regions.all[*id].config;
            let alternate = previous != ir.pattern || !c.zaa_enabled || !c.zaa_dont_alternate_fill_direction;
            previous = ir.pattern;
            let mut polys = vec![];
            let mut infills = vec![];
            for (i, _) in batch {
                let lr = &self.regions[*i];
                let c = &o.regions.all[*i].config;
                let all = c.ironing_type == AllSolid;
                let complete = all
                    && !lr.fill_surfaces.surfaces.iter().any(|s| {
                        matches!(s.surface_type, SurfaceType::InternalBridge | SurfaceType::InternalVoid)
                            || s.surface_type == SurfaceType::Internal && c.sparse_infill_density <= 95.
                    });
                for s in &lr.slices.surfaces {
                    if complete
                        || s.surface_type == SurfaceType::Top && (c.top_shell_layers > 0 || spiral)
                        || all && s.surface_type == SurfaceType::Bottom && c.bottom_shell_layers > 0
                    {
                        polys.extend(s.expolygon.contours().cloned());
                    }
                }
                if all && !complete {
                    for s in &lr.fill_surfaces.surfaces {
                        if s.surface_type == SurfaceType::InternalSolid {
                            infills.extend(s.expolygon.contours().cloned())
                        }
                    }
                }
            }
            if !infills.is_empty() || batch.len() > 1 {
                polys.extend(infills);
                polys = union_safety_offset(&polys)
            }
            let nozzle = p
                .config
                .nozzle_diameter_for_filament(ir.filament, p.is_bbl_printer)
                .ok_or(orca_toolpath::FlowError::Missing("ironing nozzle"))?;
            let inset = scale.scale(if ir.inset == 0. { 0.5 * nozzle } else { ir.inset }) as f32;
            let areas = intersection_ex(&polys, &offset(&self.lslices, -inset, Join::MITER));
            let height = ir.height * ir.spacing / nozzle;
            let attr = ExtrusionAttributes {
                role: ExtrusionRole::Ironing,
                width: Flow::rounded_rectangle_extrusion_width_from_spacing(nozzle as f32, height as f32),
                height: height as f32,
                mm3_per_mm: nozzle * height,
            };
            let mut f = Fill { spacing: ir.spacing, scale, loop_clipping: 0, overlap: 0. };
            let params = FillParams {
                density: 1.,
                anchor_length: 1000.,
                anchor_length_max: 1000.,
                dont_sort: false,
                multiline: 1,
                order: SurfaceFillOrder::Default,
                dont_adjust: true,
                smooth_factor: 0.,
                resolution: 0.0125,
            };
            let [x, y, _] = o.size;
            let sweep = SweepLayer {
                pattern: Monotonic,
                angle: ir.angle as f32,
                layer: if ir.fixed || !alternate { 0 } else { self.id },
                z: self.print_z,
                bounds: BoundingBox::new(Point::new(-x / 2, -y / 2), Point::new(x / 2, y / 2)),
                lattice_angles: [0.; 2],
                overhang_angle: 0.,
                link_max_length: scale.scaled(3. * ir.spacing),
                horizontal_move: 0.,
                symmetry_axis: None,
            };
            for area in &areas {
                let paths = match ir.pattern {
                    Concentric => f.concentric(area, params),
                    SpiralInset => f.spiral_inset(area, params),
                    _ => f.rectilinear(area, params, sweep),
                };
                if !paths.is_empty() {
                    let mut child = ExtrusionEntityCollection { no_sort: true, ..Default::default() };
                    attr.append_paths(&mut child.entities, &paths, true);
                    out[*id].entities.push(ExtrusionEntity::Collection(child));
                }
            }
        }
        Ok(out)
    }
}
