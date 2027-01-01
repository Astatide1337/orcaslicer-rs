//! GLGizmoCut3D plane manipulation in the instance translation frame.
use super::*;

pub(super) fn shift(start: DVec3, axis: DVec3, a: DVec3, b: DVec3, snap: bool) -> DVec3 {
    // Eigen divides each coordinate by the length. Multiplication by
    // its reciprocal changes the final projection by several ulps.
    let unit = |v: DVec3| {
        let length = v.length();
        if length > 0. { DVec3::from(v.to_array().map(|x| x / length)) } else { DVec3::ZERO }
    };
    let direction = unit(b - a);
    let hit = a + direction * (start - a).dot(direction);
    let normal = unit(axis);
    let distance = (hit - start).dot(normal);
    normal * if snap { distance.round() } else { distance }
}

impl Gizmo {
    pub(super) fn flip_plane(&mut self) {
        // Local X is the rightmost factor of the ZYX rotation.
        self.angles[0] += 180.;
        if self.angles[0] >= 360. {
            self.angles[0] -= 360.;
        }
        self.joinery.xy[1] *= -1.;
        for pin in &mut self.joinery.placed {
            pin.position[1] *= -1.;
        }
        let plane = self.cut_plane();
        if let Some(p) = &mut self.parts {
            p.turn_over(plane)
        }
    }
    pub(super) fn reset_plane(&mut self, center: [f64; 3]) {
        self.center = center;
        self.angles = [0.; 3];
        self.parts = None;
    }
    /// `set_center_pos`: the plane stays near the object, unless it comes closer.
    pub(super) fn move_center(&mut self, o: &orca_model::ModelObject, next: [f64; 3]) {
        let Some(bounds) = o.raw_bounding_box() else { return };
        let old = std::mem::replace(&mut self.center, next);
        let far = |p: [f64; 3]| DVec3::from(bounds.center()).distance(p.into());
        if !self.intersects_with_margin(o, 0.5) && far(next) >= far(old) {
            self.center = old;
        }
    }
}
#[test]
fn plane_drag_replay() {
    let path =
        std::env::var_os("ORCA_PLANE_DRAG_CASES").unwrap_or_else(|| "../../oracle/edit/plane_drag_expected.txt".into());
    let cases = std::fs::read_to_string(path).unwrap();
    assert!(!cases.is_empty());
    for row in cases.lines() {
        let mut fields = row.split_whitespace();
        let snap = fields.next().unwrap() == "1";
        let mut vector = || DVec3::from_array(std::array::from_fn(|_| fields.next().unwrap().parse().unwrap()));
        let actual = shift(vector(), vector(), vector(), vector(), snap);
        assert_eq!(actual.to_array().map(f64::to_bits), vector().to_array().map(f64::to_bits), "{row}");
        assert!(fields.next().is_none());
    }
}
