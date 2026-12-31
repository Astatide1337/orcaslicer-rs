//! DesignSketchTool::ray_axis_proj. Store the grab coordinate, so an
//! off-centre press does not cause the body to jump.
#[cfg(test)]
use super::*;
#[cfg(test)]
use glam::DVec3 as W;

#[cfg(test)]
#[derive(Default, Clone)]
pub(super) struct Drag {
    axis: usize,
    grab: Option<f64>,
    offset: W,
}
#[cfg(test)]
fn project(start: W, dir: W, anchor: W, axis: W) -> Option<f64> {
    let w = anchor - start;
    let b = axis.dot(dir);
    let c = dir.length_squared();
    let denom = c - b * b;
    (denom.abs() >= 1e-4 * c.max(1e-12)).then(|| (b * dir.dot(w) - c * axis.dot(w)) / denom)
}
#[cfg(test)]
impl Drag {
    fn press(&mut self, axis: usize, start: W, dir: W) {
        self.axis = axis;
        self.grab = project(start, dir, self.offset, W::AXES[axis]);
    }
    fn update(&mut self, start: W, dir: W) {
        if let Some(projection) = project(start, dir, self.offset, W::AXES[self.axis]) {
            self.offset[self.axis] += projection - *self.grab.get_or_insert(projection)
        }
    }
}
#[cfg(test)]
pub(super) fn check(id: usize) {
    let mut d = Drag::default();
    let at = |x| W::new(x, 0., 100.);
    if id == 18 {
        d.press(0, at(12.), -W::Z);
        d.update(at(13.), -W::Z);
        assert_eq!(d.offset.x, 1.);
        d.update(at(17.), -W::Z);
        assert_eq!(d.offset.x, 5.);
        d.press(0, at(8.), -W::Z);
        d.update(at(10.), -W::Z);
        assert_eq!(d.offset.x, 7.);
    } else {
        d.press(0, W::X * 100., -W::X);
        d.update(at(13.), -W::Z);
        assert_eq!(d.offset.x, 0.);
        d.update(at(15.), -W::Z);
        assert_eq!(d.offset.x, 2.);
    }
}

#[cfg(test)]
// The pick mesh lives independently of visibility. A face in the current
// printable mesh is identified by its triangle index.
pub(super) fn faces_box(bodies: &[Body], faces: &[(usize, usize)]) -> Option<[W; 2]> {
    let mut a = W::splat(f64::INFINITY);
    let mut b = W::splat(f64::NEG_INFINITY);
    for &(body, face) in faces {
        let Some(mesh) = bodies.get(body) else { continue };
        let Some(t) = mesh.triangles.get(face) else { continue };
        for &i in t {
            let p = W::from(mesh.vertices[i as usize]);
            a = a.min(p);
            b = b.max(p);
        }
    }
    a.is_finite().then_some([a, b])
}
#[cfg(test)]
pub(super) fn check_pick() {
    let bodies = [0., 100.].map(|x| Body {
        vertices: vec![[x, 0., 0.], [x + 10., 0., 0.], [x, 10., 5.]],
        triangles: vec![[0, 1, 2]],
        ..Default::default()
    });
    let [a, b] = faces_box(&bodies, &[(1, 0)]).unwrap();
    assert_eq!((a.x, b.x, b.z), (100., 110., 5.));
    assert!(faces_box(&bodies, &[]).is_none());
    let [a, b] = faces_box(&bodies, &[(1, 0), (0, 0)]).unwrap();
    assert_eq!((a.x, b.x), (0., 110.));
}
