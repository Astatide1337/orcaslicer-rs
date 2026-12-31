//! GLGizmoBrimEars.cpp: what the tool knows of the first layer.
use orca_geometry::{
    ExPolygon, Point, Polygon, Scale, Transformation, diff_ex, douglas_peucker, union_ex, union_ex_pair,
};
use orca_mesh::slicer::{MeshSlicingParams, MeshSlicingParamsEx, slice_mesh_ex};
use orca_model::{BrimPoint, ModelObject, ModelVolumeType};

/// `GLGizmoBrimEars::first_layer_slicer`
pub fn first_layer(
    obj: &ModelObject,
    index: usize,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<Vec<ExPolygon>, &'static str> {
    let instance = obj.instances.get(index).ok_or("missing instance")?.transform;
    let (mut solid, mut negative) = (vec![], vec![]);
    for (i, v) in obj.volumes.iter().enumerate() {
        if !progress(i, obj.volumes.len()) {
            return Err("brim ears cancelled");
        }
        let dst = match v.kind {
            ModelVolumeType::ModelPart => &mut solid,
            ModelVolumeType::NegativeVolume => &mut negative,
            _ => continue,
        };
        let trafo = instance.compose(v.transform);
        let params = MeshSlicingParamsEx {
            base: MeshSlicingParams { trafo, ..Default::default() },
            closing_radius: 0.1,
            extra_offset: 0.05,
            resolution: 0.01,
        };
        let layer = slice_mesh_ex(&v.mesh, &[0.1], params).remove(0);
        *dst = union_ex_pair(dst, &layer);
    }
    if !progress(obj.volumes.len(), obj.volumes.len()) {
        return Err("brim ears cancelled");
    }
    Ok(diff_ex(&solid, &negative))
}

/// `GLGizmoBrimEars::get_detection_radius_max`: from where on a larger radius changes nothing.
pub fn ear_detection_limit(layer: &[ExPolygon]) -> f64 {
    let mut limit = 0_f64;
    for ex in layer {
        let mut ring = ex.contour.points.clone();
        ring.extend(ring.first().copied());
        let count = |tolerance: f64| douglas_peucker(&ring, Scale::Standard.scale(tolerance)).len();
        let mut tolerance = 0.;
        let (mut fewest, mut repeated) = (count(0.), 0);
        for _ in 0..101 {
            tolerance += 10.;
            let now = count(tolerance);
            if now == fewest {
                repeated += 1;
                if repeated > 1 {
                    break;
                }
            }
            fewest = now;
        }
        for _ in 0..101 {
            tolerance -= 1.;
            let now = count(tolerance);
            if now > fewest {
                break;
            }
            fewest = now;
        }
        limit = limit.max(tolerance + 1.);
    }
    if limit > 0. && limit <= 100. { limit } else { 100. }
}

/// `GLGizmoBrimEars::find_single`: the ears that hold on to the object neither directly nor over other ears.
pub fn loose_brim_ears(ears: &[BrimPoint], instance: Transformation, layer: &[ExPolygon]) -> Vec<bool> {
    let s = Scale::Standard;
    let circles: Vec<ExPolygon> = ears
        .iter()
        .map(|ear| {
            let [x, y, _] = ear.transform(instance).map(|v| s.scale(v.into()) as i64);
            let radius = s.scale(ear.head_front_radius.into()).trunc();
            let points = (0..24).map(|i| {
                let (sin, cos) = (f64::from(i) * std::f64::consts::TAU / 24.).sin_cos();
                Point::rounded(radius * cos, radius * sin) + Point::new(x, y)
            });
            ExPolygon { contour: Polygon::new(points.collect()), holes: vec![] }
        })
        .collect();
    let mut loose = vec![true; ears.len()];
    let mut held = layer.to_vec();
    while let Some(i) = (0..ears.len()).find(|&i| loose[i] && held.iter().any(|h| h.overlaps(&circles[i]))) {
        loose[i] = false;
        held.push(circles[i].clone());
        held = union_ex(&held);
    }
    loose
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f64, side: f64) -> ExPolygon {
        let at = |x: f64, y: f64| Point::rounded(x * 1e6, y * 1e6);
        let ring = vec![at(x, 0.), at(x + side, 0.), at(x + side, side), at(x, side)];
        ExPolygon { contour: Polygon::new(ring), holes: vec![] }
    }

    #[test]
    fn the_limit_is_where_the_outline_stops_changing() {
        assert_eq!(ear_detection_limit(&[]), 100.);
        // The far corner of a square of 20 is 28.28 from the first one, the two others 14.14 from the line to it.
        assert_eq!(ear_detection_limit(&[square(0., 20.)]), 29.);
        // A larger one looks the same at 10 and 20 already, and the search down from there finds no end.
        assert_eq!(ear_detection_limit(&[square(0., 40.)]), 100.);
        assert_eq!(ear_detection_limit(&[square(0., 20.), square(50., 40.)]), 29.);
    }

    #[test]
    fn ears_hold_over_other_ears() {
        let ear = |x: f32| BrimPoint { pos: [x, 10., 0.], head_front_radius: 3. };
        let layer = [square(0., 20.)];
        // The first touches only the second, which comes later in the list, and the last none.
        let ears = [ear(27.), ear(22.), ear(10.), ear(40.)];
        assert_eq!(loose_brim_ears(&ears, Default::default(), &layer), [false, false, false, true]);
        assert_eq!(loose_brim_ears(&ears[..1], Default::default(), &layer), [true]);
        assert!(loose_brim_ears(&ears, Default::default(), &[]).iter().all(|&l| l));
    }
}
