//! GLGizmoCut3D plane manipulation in the instance translation frame.
use super::*;

fn shift(start: DVec3, axis: DVec3, a: DVec3, b: DVec3, snap: bool) -> DVec3 {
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
    pub(crate) fn plane_input(&mut self, scene: &Scene, m: Mat4, r: &Response) -> bool {
        if self.id != "gizmo_cut" || matches!(self.joinery.mode, Joint::Connector(_)) {
            return false;
        }
        let clicked = r.clicked_by(PointerButton::Primary);
        if !clicked && !r.dragged_by(PointerButton::Primary) {
            self.drag = None;
            return false;
        }
        let Some(o) = scene.model.objects.get(self.selected) else { return false };
        let Some(bounds) = o.raw_bounding_box() else { return false };
        let offset = DVec3::from(o.instances[0].transform.offset());
        let plane = self.cut_plane();
        let ndc = |p: Pos2| {
            let q = (p - r.rect.center()) / r.rect.size();
            V2::new(2. * q.x, -2. * q.y)
        };
        if clicked || r.drag_started_by(PointerButton::Primary) {
            self.drag = None;
            let Some(p) = r.ctx.input(|i| i.pointer.press_origin()).or_else(|| r.interact_pointer_pos()) else {
                return false;
            };
            let Some([x, y]) = connectors::plane_hit(m, ndc(p), offset, plane) else { return false };
            if x.abs().max(y.abs()) > DVec3::from(bounds.size()).length() * 0.55 {
                return false;
            }
            if clicked {
                self.flip_plane();
                return true;
            }
            self.drag = Some((DVec3::from(self.center), offset + DVec3::from(plane.transform_point([x, y, 0.]))));
        }
        let Some((origin, start)) = self.drag else { return false };
        let Some(p) = r.interact_pointer_pos() else { return true };
        let inv = m.inverse();
        let [a, b] = [0., 1.].map(|z| inv.project_point3(ndc(p).extend(z)).as_dvec3());
        let axis = DVec3::from(plane.linear().map(|row| row[2]));
        let next = origin + shift(start, axis, a, b, r.ctx.input(|i| i.modifiers.shift));
        let old = self.center;
        self.center = next.to_array();
        let center = DVec3::from(bounds.center());
        if !self.intersects_with_margin(o, 0.5) && center.distance(next) >= center.distance(old.into()) {
            self.center = old;
        }
        if self.center != old {
            self.parts = None;
        }
        true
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
