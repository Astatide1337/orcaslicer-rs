//! Native plate arrangement (Arrange.cpp and ModelArrange.cpp).
pub mod imex;
mod model;
mod pack;
mod params;
mod subplex;
pub use model::*;
use orca_geometry::*;
pub use pack::*;
pub use params::*;
use std::f64::consts::{FRAC_PI_2, PI};

#[derive(Clone, Debug)]
pub struct ArrangePolygon {
    pub poly: ExPolygon,
    pub translation: Point,
    pub rotation: f64,
    pub inflation: i64,
    pub bed_idx: i32,
    pub priority: i32,
    pub itemid: usize,
    pub is_virt_object: bool,
    pub is_extrusion_cali_object: bool,
    pub is_wipe_tower: bool,
    pub has_tree_support: bool,
    pub extrude_ids: Vec<i32>,
    pub bed_temp: i32,
    pub print_temp: i32,
    pub first_print_temp: i32,
    pub vitrify_temp: i32,
    pub filament_temp_type: Temperature,
    pub first_bed_temp: i32,
    pub height: f64,
    pub z_range: Option<[f64; 2]>,
    pub is_bed_exclusion: bool,
    pub bed_exclusion_extruder_ids: Vec<i32>,
    pub bed_exclusion_extruder_id: i32,
    pub brim_width: f64,
    pub name: String,
}
impl Default for ArrangePolygon {
    fn default() -> Self {
        Self {
            poly: Default::default(),
            translation: Point::default(),
            rotation: 0.,
            inflation: 0,
            bed_idx: -1,
            priority: 0,
            itemid: 0,
            is_virt_object: false,
            is_extrusion_cali_object: false,
            is_wipe_tower: false,
            has_tree_support: false,
            extrude_ids: vec![],
            bed_temp: 0,
            print_temp: 0,
            first_print_temp: 0,
            vitrify_temp: 0,
            filament_temp_type: Temperature::Compatible,
            first_bed_temp: 0,
            height: 0.,
            z_range: None,
            is_bed_exclusion: false,
            bed_exclusion_extruder_ids: vec![],
            bed_exclusion_extruder_id: -1,
            brim_width: 0.,
            name: String::new(),
        }
    }
}
impl ArrangePolygon {
    pub fn transformed_poly(&self) -> ExPolygon {
        let mut poly = self.poly.clone();
        for p in poly.contours_mut().flat_map(|c| &mut c.points) {
            *p = p.rotated(self.rotation) + self.translation;
        }
        poly
    }
    fn outline(&self, inflation: i64, angle: f64) -> Polygon {
        let mut outline = if inflation != 0 {
            // process_arrangeable reverses CCW input before offsetting. The
            // direction affects short-edge removal and square joins.
            let mut poly = self.poly.clone();
            poly.contour.set_counter_clockwise(false);
            offset_ex(&poly, inflation as f32, Join::SQUARE).into_iter().next().map(|p| p.contour)
        } else {
            None
        }
        .unwrap_or_else(|| self.poly.contour.clone());
        if angle != 0. {
            for p in &mut outline.points {
                *p = p.rotated(angle);
            }
        }
        outline
    }
}
pub fn has_bed_exclusion_regions(items: &[ArrangePolygon]) -> bool {
    items.iter().any(|a| a.is_bed_exclusion)
}
pub fn bed_exclusion_applies(a: &ArrangePolygon, b: &ArrangePolygon) -> bool {
    if !b.is_bed_exclusion {
        return false;
    }
    if let (Some([x, y]), Some([u, v])) = (a.z_range, b.z_range)
        && (x.max(y) < u.min(v) - EPSILON || u.max(v) < x.min(y) - EPSILON)
    {
        return false;
    }
    b.bed_exclusion_extruder_id < 0
        || a.bed_exclusion_extruder_ids.is_empty()
        || a.bed_exclusion_extruder_ids.contains(&b.bed_exclusion_extruder_id)
}
mod orient;
pub use orient::{
    FanDirection, OrientParams, Orientation, orient, orient_for_cooling, orient_instance, orient_mesh, orient_object,
};
trait Bounds {
    fn extents(&self) -> BoundingBox;
}
impl Bounds for Polygon {
    fn extents(&self) -> BoundingBox {
        BoundingBox::from_points(&self.points, true)
    }
}
