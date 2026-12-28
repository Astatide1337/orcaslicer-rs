//! Support clearance at a tilted build plate, a moving belt or a bed collision volume.
use crate::{GeneratorLayer, Kind};
use orca_geometry::*;
use orca_slicer::{
    print::{PrintObject, PrintSettings},
    slicing::{BeltAxis, SlicingParameters},
};

#[derive(Clone, Copy)]
pub struct BeltFloor {
    pub shear: f64,
    pub axis: BeltAxis,
    pub shift: f64,
    pub offset: f64,
}
impl BeltFloor {
    pub fn new(p: &SlicingParameters, offset: f64) -> Option<Self> {
        (p.belt_floor_shear_factor.abs() >= EPSILON).then_some(Self {
            shear: p.belt_floor_shear_factor,
            axis: p.belt_floor_from_axis,
            shift: p.belt_floor_z_shift,
            offset,
        })
    }
    pub fn floor_z(self, point: Point) -> f64 {
        self.shear * Scale::Standard.unscaled(if self.axis == BeltAxis::X { point.x } else { point.y })
            + self.offset
            + self.shift
    }
    pub(crate) fn polygon_landed(self, poly: &ExPolygon, z: f64) -> bool {
        poly.contour.points.iter().all(|&p| z <= self.floor_z(p))
    }
    pub(crate) fn node_landed(self, pos: Point, r: f64, z: f64) -> bool {
        z <= self.floor_z(pos) - self.shear.abs() * r.max(0.)
    }
    pub fn half_plane(self, z: f64, surface: bool) -> Polygon {
        let cut = Scale::Standard.scaled((z - self.shift - self.offset) / self.shear);
        let bound = Scale::Standard.scaled(1000.);
        let mut lo = [-bound; 2];
        let mut hi = [bound; 2];
        let axis = usize::from(self.axis == BeltAxis::Y);
        if (self.shear > 0.) == surface {
            lo[axis] = cut;
        } else {
            hi[axis] = cut;
        }
        Polygon {
            points: vec![
                Point::new(lo[0], lo[1]),
                Point::new(hi[0], lo[1]),
                Point::new(hi[0], hi[1]),
                Point::new(lo[0], hi[1]),
            ],
        }
    }
    pub fn trim(self, layers: &mut [GeneratorLayer]) {
        for l in layers {
            l.polygons = diff(&l.polygons, &[self.half_plane(l.print_z, true)][..]);
        }
    }
}

pub(crate) fn trim_exclusions(
    print: &PrintSettings,
    o: &PrintObject,
    filaments: &[u32],
    layers: &mut [(&mut GeneratorLayer, bool)],
) {
    if !print.full_config.has_bed_exclude_volumes() {
        return;
    }
    let masks = exclusions(print, o, filaments, layers.iter().map(|(l, _)| (l.kind, l.bottom_print_z(), l.print_z)));
    for ((layer, _), mask) in layers.iter_mut().zip(masks) {
        if !mask.is_empty() {
            for ps in
                [Some(&mut layer.polygons), layer.contact.as_mut(), layer.overhang.as_mut(), layer.enforcer.as_mut()]
                    .into_iter()
                    .flatten()
            {
                if !ps.is_empty() {
                    *ps = diff_with(ps, &mask, Safety::Offset);
                }
            }
        }
    }
}

pub(crate) fn exclusions(
    print: &PrintSettings,
    o: &PrintObject,
    filaments: &[u32],
    layers: impl Iterator<Item = (Kind, f64, f64)>,
) -> Vec<Vec<Polygon>> {
    use orca_config::{bed::bed_exclusion_extruder_for_filament, mixer::expand_mixed_filaments};
    if !print.full_config.has_bed_exclude_volumes() {
        return vec![];
    }
    let regions = print.full_config.get_bed_excluded_regions_by_extruder();
    let c = &print.config;
    let selected = |configured: i32| {
        let ids = if configured > 0 { vec![(configured - 1) as u32] } else { filaments.to_vec() };
        let expanded = expand_mixed_filaments(&ids, &c.filament_is_mixed, &c.filament_mixed_components);
        let result: Option<Vec<_>> = expanded
            .iter()
            .map(|&id| {
                bed_exclusion_extruder_for_filament(
                    id as usize,
                    &c.filament_map,
                    c.filament_map_mode,
                    print.is_bbl_printer,
                    false,
                    regions.len(),
                )
            })
            .collect();
        let mut result = result.filter(|v| !v.is_empty()).unwrap_or_else(|| (0..regions.len()).collect());
        result.sort_unstable();
        result.dedup();
        result
    };
    let base = selected(o.config.support_filament);
    let interface = selected(o.config.support_interface_filament);
    let origin = Point::new_scale(print.scale, print.origin[0], print.origin[1]);
    let mut both = base.clone();
    both.extend_from_slice(&interface);
    both.sort_unstable();
    both.dedup();
    layers
        .map(|(kind, bottom, top)| {
            let ids = match kind {
                Kind::RaftInterface
                | Kind::BottomContact
                | Kind::BottomInterface
                | Kind::TopContact
                | Kind::TopInterface => &interface,
                Kind::Unknown => &both,
                _ => &base,
            };
            let mut areas = vec![];
            for instance in &o.instances {
                let shift = origin - instance.shift;
                let mut footprints = vec![];
                for r in ids.iter().flat_map(|&i| &regions[i]) {
                    if r.collision && r.z_max >= r.z_min && top >= r.z_min - 1e-6 && bottom <= r.z_max + 1e-6 {
                        footprints.push(Polygon {
                            points: r.polygon.iter().map(|&[x, y]| Point::new(x as i64, y as i64) + shift).collect(),
                        });
                    }
                }
                areas.extend(offset_ex(&union_ex(&footprints), print.scale.scaled_epsilon() as f32, Join::MITER));
            }
            union(&areas)
        })
        .collect()
}

pub(crate) fn tree_bed(print: &PrintSettings, instance_shift: Point) -> Polygon {
    let mut bed = if print.config.bed_exclude_area.len() < 3 && !print.full_config.has_bed_exclude_volumes() {
        Polygon::new(print.config.get_bed_shape(false))
    } else {
        print.config.get_bed_shape_with_excluded_area(false)
    };
    let shift = orca_geometry::Point::new_scale(print.scale, print.origin[0], print.origin[1]) - instance_shift;
    for point in &mut bed.points {
        *point += shift
    }
    bed
}
