use super::*;
use orca_config::DynamicConfig;
#[derive(Clone, Debug)]
pub struct ArrangeParams {
    pub scale: Scale,
    pub min_obj_distance: i64,
    pub accuracy: f32,
    pub parallel: bool,
    pub allow_rotations: bool,
    pub do_final_align: bool,
    pub allow_multi_materials_on_same_plate: bool,
    pub avoid_extrusion_cali_region: bool,
    pub is_seq_print: bool,
    pub align_to_y_axis: bool,
    pub bed_shrink: [f32; 2],
    pub brim_skirt_distance: f32,
    pub clearance_height_to_rod: f32,
    pub clearance_height_to_lid: f32,
    pub clearance_radius: f32,
    pub object_skirt_offset: f32,
    pub nozzle_height: f32,
    pub printable_height: f32,
    pub compacted_tower: bool,
    pub compacted_tower_growth: i64,
    pub clearance_dist_to_rod: f32,
    pub align_center: [f64; 2],
    pub is_belt: bool,
    pub belt_axis: usize,
    pub belt_reversed: bool,
    pub belt_tilt_slope: f32,
    pub excluded_regions: Vec<ArrangePolygon>,
    pub nonpreferred_regions: Vec<ArrangePolygon>,
}
impl Default for ArrangeParams {
    fn default() -> Self {
        Self {
            scale: Scale::Standard,
            min_obj_distance: 0,
            accuracy: 1.,
            parallel: true,
            allow_rotations: false,
            do_final_align: true,
            allow_multi_materials_on_same_plate: true,
            avoid_extrusion_cali_region: true,
            is_seq_print: false,
            align_to_y_axis: false,
            bed_shrink: [1.; 2],
            brim_skirt_distance: 0.,
            clearance_height_to_rod: 0.,
            clearance_height_to_lid: 0.,
            clearance_radius: 0.,
            object_skirt_offset: 0.,
            nozzle_height: 0.,
            printable_height: 256.,
            compacted_tower: false,
            compacted_tower_growth: -1,
            clearance_dist_to_rod: 0.,
            align_center: [0.5; 2],
            is_belt: false,
            belt_axis: 1,
            belt_reversed: false,
            belt_tilt_slope: 1.,
            excluded_regions: vec![],
            nonpreferred_regions: vec![],
        }
    }
}
pub fn update_arrange_params(p: &mut ArrangeParams, cfg: &DynamicConfig) {
    p.brim_skirt_distance = cfg.get_real_skirt_dist();
    for v in &mut p.bed_shrink {
        *v += p.brim_skirt_distance;
    }
}
pub fn update_arrange_items(
    selected: &mut [ArrangePolygon],
    fixed: &mut [ArrangePolygon],
    cfg: &DynamicConfig,
    p: &mut ArrangeParams,
) {
    update_arrange_params(p, cfg);
    update_selected_items_axis_align(selected, p);
    update_selected_items_inflation(selected, &cfg.get_bed_shape_with_share(true), p);
    update_unselected_items_inflation(fixed, p);
}
pub fn compacted_tower_arrange_clearance(items: &[ArrangePolygon], p: &ArrangeParams, radius: f64) -> f64 {
    if !items.is_empty() && items.iter().all(|a| a.height <= p.nozzle_height as f64 + EPSILON) { 4. } else { radius }
}
pub fn get_shrink_bedpts(mut bed: Vec<Point>, p: &ArrangeParams) -> Vec<Point> {
    let c = BoundingBox::from_points(&bed, true).center();
    let [x, y] = p.bed_shrink.map(|v| p.scale.scaled_f32(v));
    for q in &mut bed {
        q.x += if c.x >= q.x { x } else { -x };
        q.y += if c.y >= q.y { y } else { -y };
    }
    bed
}
pub fn update_unselected_items_inflation(items: &mut [ArrangePolygon], p: &ArrangeParams) {
    let mut gap = 1f32;
    if p.is_seq_print {
        gap = gap.max(p.scale.unscaled_f32(p.min_obj_distance) / 2. + p.bed_shrink[0] + 1.);
    }
    for a in items {
        a.inflation = if a.is_virt_object {
            if p.is_seq_print {
                let [x, y] = p.bed_shrink.map(|v| p.scale.scaled_f32(v.min(0.)));
                for q in a.poly.contours_mut().flat_map(|c| &mut c.points) {
                    *q += Point::new(x, y);
                }
            }
            if a.is_extrusion_cali_object { 0 } else { p.scale.scaled(gap.into()) }
        } else if p.min_obj_distance == 0 {
            p.scale.scaled(a.brim_width)
        } else {
            p.min_obj_distance / 2
        };
    }
}
pub(super) fn is_box(bed: &Polygon) -> bool {
    1. - bed.area().abs() / bed.extents().area() < 1e-3
}
pub fn update_selected_items_inflation(items: &mut [ArrangePolygon], bed: &[Point], p: &mut ArrangeParams) {
    let s = p.scale;
    if p.is_seq_print {
        let clearance = if items.iter().all(|a| a.height < (p.nozzle_height as f64)) {
            4f32.max(p.object_skirt_offset * 2.)
        } else {
            p.clearance_radius
        };
        p.min_obj_distance = p.min_obj_distance.max(s.scaled(clearance as f64 + 0.001));
    }
    let tree = items.iter().any(|a| a.has_tree_support);
    let brim = items.iter().map(|a| a.brim_width).fold(0., f64::max) / if tree { 2. } else { 1. };
    let mut reach = if p.is_seq_print {
        p.min_obj_distance / 2
    } else if is_box(&Polygon::new(bed.to_vec())) {
        (p.min_obj_distance / 2 - s.scaled(brim)).max(0)
    } else {
        0
    };
    let dim = BoundingBox::from_points(bed, true).size();
    let slack = s.scaled(EPSILON);
    let plain = dim - Point::new(1, 1).mul_trunc((2 * s.scaled_f32(p.brim_skirt_distance)) as f64);
    let fits = |v: Point| v.x <= plain.x && v.y <= plain.y;
    let largest = loop {
        let mut max = Point::default();
        let mut retry = false;
        let room = plain + Point::new(1, 1).mul_trunc((2 * (reach - slack)) as f64);
        for a in &mut *items {
            a.inflation = if p.min_obj_distance != 0 {
                p.min_obj_distance / 2
            } else {
                s.scaled(if tree { brim } else { a.brim_width })
            };
            let mut angle = a.rotation;
            let mut bare = a.outline(0, angle).extents().size();
            if p.allow_rotations && !p.is_seq_print && !fits(bare) {
                for turn in [0., FRAC_PI_2, angle + FRAC_PI_2] {
                    let v = a.outline(0, turn).extents().size();
                    if fits(v) {
                        bare = v;
                        angle = turn;
                        break;
                    }
                }
            }
            if !p.allow_rotations && !fits(bare) {
                continue;
            }
            let mut size = a.outline(a.inflation, angle).extents().size();
            for _ in 0..2 {
                if p.is_seq_print || a.inflation <= 0 || (size.x <= room.x && size.y <= room.y) {
                    break;
                }
                let mut ratio = 1f64;
                for (r, b, v) in [(room.x, bare.x, size.x), (room.y, bare.y, size.y)] {
                    if v > r {
                        ratio = ratio.min((r - b) as f64 / (v - b) as f64);
                    }
                }
                a.inflation = (a.inflation as f64 * ratio.max(0.)) as i64;
                size = a.outline(a.inflation, angle).extents().size();
            }
            max.x = max.x.max(size.x);
            max.y = max.y.max(size.y);
            retry |= a.inflation + slack < reach;
        }
        if !retry || reach == 0 {
            break max;
        }
        reach = 0;
    };
    for (v, delta) in p.bed_shrink.iter_mut().zip([dim.x - largest.x, dim.y - largest.y]) {
        if !items.is_empty() {
            *v = v.min(p.brim_skirt_distance.max((s.unscaled(delta + 2 * (reach - slack)) / 2.).max(0.) as f32));
        }
        *v -= s.unscaled_f32(reach);
    }
}
pub fn update_selected_items_axis_align(items: &mut [ArrangePolygon], p: &ArrangeParams) {
    if !p.align_to_y_axis {
        return;
    }
    for item in items {
        let pts = item.transformed_poly().contour.points;
        let Some(last) = pts.last() else { continue };
        let (mut x, mut y) = (last.x as f64, last.y as f64);
        let (mut a, mut u, mut v, mut xx, mut xy, mut yy) = (0., 0., 0., 0., 0., 0.);
        for pt in pts {
            let (i, j) = (pt.x as f64, pt.y as f64);
            let d = x * j - i * y;
            let (sx, sy) = (x + i, y + j);
            a += d;
            u += d * sx;
            v += d * sy;
            xx += d * (x * sx + i * i);
            xy += d * (x * (sy + y) + i * (sy + j));
            yy += d * (y * sy + j * j);
            x = i;
            y = j;
        }
        if a.abs() <= EPSILON {
            continue;
        }
        let area = a * 0.5;
        let cx = u * (1. / 6.) / area;
        let cy = v * (1. / 6.) / area;
        let aa = xx * (1. / 12.) / area - cx * cx;
        let b = xy * (1. / 24.) / area - cx * cy;
        let c = yy * (1. / 12.) / area - cy * cy;
        if aa.abs().min(c.abs()) > 0.66 * aa.abs().max(c.abs()) {
            continue;
        }
        let angle = FRAC_PI_2 - (2. * b).atan2(aa - c) / 2.;
        if (angle.abs() - PI).abs() >= 0.01 {
            item.rotation += angle;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_exclusions_by_range_and_tool() {
        let mut item =
            ArrangePolygon { z_range: Some([8., 2.]), bed_exclusion_extruder_ids: vec![3], ..Default::default() };
        let fixed = ArrangePolygon {
            z_range: Some([10., 8. + EPSILON]),
            is_bed_exclusion: true,
            bed_exclusion_extruder_id: 3,
            ..Default::default()
        };
        assert!(bed_exclusion_applies(&item, &fixed));
        item.z_range = Some([0., 7.]);
        assert!(!bed_exclusion_applies(&item, &fixed));
        item.z_range = None;
        item.bed_exclusion_extruder_ids = vec![1];
        assert!(!bed_exclusion_applies(&item, &fixed));
    }
    #[test]
    fn clearance_and_axis_alignment() {
        let mut p = ArrangeParams {
            is_seq_print: true,
            align_to_y_axis: true,
            nozzle_height: 5.,
            clearance_radius: 12.,
            ..Default::default()
        };
        let bed = BoundingBox::new(Point::default(), Point::new(200_000_000, 200_000_000)).polygon();
        let mut items = [ArrangePolygon {
            poly: ExPolygon {
                contour: BoundingBox::new(Point::default(), Point::new(60_000_000, 10_000_000)).polygon(),
                holes: vec![],
            },
            height: 4.,
            ..Default::default()
        }];
        update_selected_items_axis_align(&mut items, &p);
        assert_eq!(items[0].rotation, FRAC_PI_2);
        update_selected_items_inflation(&mut items, &bed.points, &mut p);
        assert_eq!(items[0].inflation, p.scale.scaled(4.001) / 2);
        items[0].height = 5.;
        update_selected_items_inflation(&mut items, &bed.points, &mut p);
        assert_eq!(items[0].inflation, p.scale.scaled(12.001) / 2);
    }
}
