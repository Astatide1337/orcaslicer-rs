//! DesignSketchTool::ray_axis_proj. Store the grab coordinate, so an
//! off-centre press does not cause the body to jump.
use super::*;
use glam::DVec3 as W;

#[derive(Default, Clone)]
pub(super) struct Drag {
    axis: usize,
    grab: Option<f64>,
    offset: W,
}
fn project(start: W, dir: W, anchor: W, axis: W) -> Option<f64> {
    let w = anchor - start;
    let b = axis.dot(dir);
    let c = dir.length_squared();
    let denom = c - b * b;
    (denom.abs() >= 1e-4 * c.max(1e-12)).then(|| (b * dir.dot(w) - c * axis.dot(w)) / denom)
}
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
pub(super) fn arrows(ui: &Ui, response: &Response, p: &Painter, scale: f32) -> Option<[f64; 3]> {
    let id = response.id.with("move");
    let origin = response.rect.center();
    let ray = |pt: Pos2| {
        let v = (pt - origin) / scale;
        let (x, y) = (v.x as f64 / 2., v.y as f64 / 3.);
        W::new(x + y, -x + y, -2. * y)
    };
    let mut drag = ui.data_mut(|d| d.remove_temp::<Drag>(id));
    if !response.hovered() && drag.is_none() && !response.drag_started() {
        return None;
    }
    for (i, (dir, c)) in [
        (vec2(1., 0.5), Color32::LIGHT_RED),
        (vec2(-1., 0.5), Color32::LIGHT_GREEN),
        (vec2(0., -1.), Color32::LIGHT_BLUE),
    ]
    .into_iter()
    .enumerate()
    {
        let u = dir.normalized();
        let v = u * 50.;
        let tip = origin + v;
        p.arrow(origin, v, Stroke::new(3., c));
        p.text(tip + u * 10., Align2::CENTER_CENTER, ["X", "Y", "Z"][i], FontId::proportional(12.), c);
        if response.drag_started()
            && let Some(pt) = ui.input(|i| i.pointer.press_origin())
        {
            let delta = pt - origin;
            if (delta - u * delta.dot(u).clamp(5., 50.)).length() < 6. {
                let mut started = Drag::default();
                started.press(i, ray(pt), W::ONE);
                drag = Some(started)
            }
        }
    }
    let mut drag = drag?;
    if let Some(pos) = response.interact_pointer_pos() {
        drag.update(ray(pos), W::ONE);
    }
    p.text(
        response.rect.left_top(),
        Align2::LEFT_TOP,
        format!("{:.2} mm", drag.offset[drag.axis]),
        FontId::proportional(12.),
        ui.visuals().text_color(),
    );
    if response.drag_stopped() {
        return (drag.offset.length() > 1e-7).then(|| drag.offset.to_array());
    }
    if response.dragged() {
        ui.data_mut(|d| d.insert_temp(id, drag));
    }
    None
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
