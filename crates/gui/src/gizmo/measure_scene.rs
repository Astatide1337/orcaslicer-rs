//! What the Measure and Assembly tools show in the scene: `GLGizmoMeasure::on_render` and `render_dimensioning`.
use super::cut_scene::{ndc, project};
use super::*;
use crate::manipulation::grabber;
use crate::panel::im::{self, FONT};
use crate::render::Corner;
use measure::Feature;
use std::f64::consts::{PI, TAU};

/// `SELECTED_1ST_COLOR`, `SELECTED_2ND_COLOR`, `NEUTRAL_COLOR` and `HOVER_COLOR`
const CHOSEN: [Vec3; 2] = [Vec3::new(0.25, 0.75, 0.75), Vec3::new(0.75, 0.25, 0.75)];
const NEUTRAL: Vec3 = Vec3::splat(0.5);
const OVER: Vec3 = Vec3::new(0., 1., 0.);
/// The radius of points and of lines in pixels
const BALL: f64 = 7.5;
const TUBE: f64 = 5.;
/// `MEASURE_PLNE_NORMAL_OFFSET`
const LIFT: f64 = 0.05;
/// `TRIANGLE_BASE` and `TRIANGLE_HEIGHT`
const ARROW: [f64; 2] = [10., 10. * 1.618033];
const LIGHT_GRAY: Color32 = Color32::from_rgb(191, 191, 191);

/// What the pointer is over.
#[derive(Default)]
pub(super) struct Hover {
    feature: Option<(Hit, Picked)>,
    /// With Shift, the point of the feature
    point: Option<DVec3>,
    /// The ball of a selected feature, which goes before all others
    ball: Option<usize>,
}

/// Triangles with the place and the normal of their corners
type Solid = Vec<[[DVec3; 2]; 3]>;
/// A surface of `u` by `v` fields, as the generators in GLModel.cpp split it
fn grid(u: usize, v: usize, at: impl Fn(usize, usize) -> [DVec3; 2]) -> Solid {
    (0..u * v)
        .flat_map(|k| {
            let (i, j) = (k / v, k % v);
            let [a, b, c, d] = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
            [[a, b, c], [a, c, d]]
        })
        .collect()
}
fn circle(i: usize, n: usize) -> DVec3 {
    let (y, x) = (TAU * i as f64 / n as f64).sin_cos();
    DVec3::new(x, y, 0.)
}
fn ball(middle: DVec3, radius: f64) -> Solid {
    grid(16, 16, |i, j| {
        let (z, xy) = (PI * (0.5 - i as f64 / 16.)).sin_cos();
        let n = circle(j, 16) * xy + DVec3::Z * z;
        [middle + n * radius, n]
    })
}
fn rod([a, b]: [DVec3; 2], radius: f64) -> Solid {
    let along = (b - a).normalize_or_zero();
    let turn = DQuat::from_rotation_arc(DVec3::Z, along);
    let on = |i| turn * circle(i, 16);
    let mut out = grid(16, 1, |i, j| [[a, b][j] + on(i) * radius, on(i)]);
    for (end, normal) in [(a, -along), (b, along)] {
        out.extend(grid(16, 1, |i, j| [end + on(i) * radius * j as f64, normal]));
    }
    out
}
fn ring(center: DVec3, normal: DVec3, radius: f64, thick: f64) -> Solid {
    let turn = DQuat::from_rotation_arc(DVec3::Z, normal);
    grid(64, 16, |i, j| {
        let out = turn * circle(i, 64);
        let around = circle(j, 16);
        let n = out * around.x + normal * around.y;
        [center + out * radius + n * thick, n]
    })
}
/// Where a line first meets a body
fn cast(solid: &Solid, [from, along]: [DVec3; 2]) -> Option<DVec3> {
    let hit = |t: &[[DVec3; 2]; 3]| {
        let (u, v, w) = (t[1][0] - t[0][0], t[2][0] - t[0][0], from - t[0][0]);
        let p = along.cross(v);
        let k = 1. / u.dot(p);
        let (a, q) = (w.dot(p) * k, w.cross(u));
        let b = along.dot(q) * k;
        (a >= 0. && b >= 0. && a + b <= 1.).then(|| v.dot(q) * k)
    };
    let near = solid.iter().filter_map(hit).min_by(f64::total_cmp)?;
    Some(from + along * near)
}
fn patches(mesh: &Arc<orca_mesh::IndexedTriangleSet>) -> Arc<Patches> {
    static KNOWN: painting::PerMesh<Patches> = painting::PerMesh::new();
    KNOWN.get(mesh, |mesh| measure::patches(mesh, |_, _| true))
}
type Patches = Result<Vec<measure::Patch>, &'static str>;
fn solid(feature: &Picked, hit: &Hit, scene: &Scene, zoom: f64) -> Solid {
    match feature {
        Picked::Point(p) => ball((*p).into(), BALL / zoom),
        Picked::Edge(e, _) => rod(e.map(DVec3::from), TUBE / zoom),
        Picked::Circle { center, normal, radius } => ring((*center).into(), (*normal).into(), *radius, TUBE / zoom),
        Picked::Plane { index, .. } => {
            let mesh = &scene.model.objects[hit.object].volumes[hit.volume].mesh;
            let known = patches(mesh);
            let Ok(known) = known.as_ref() else { return vec![] };
            let side = glam::DMat3::from_cols_array_2d(&hit.world.linear()).determinant().signum();
            let face = |&f: &usize| {
                let p = mesh.indices()[f].map(|k| Vec3::from(mesh.vertices()[k]).as_dvec3());
                let lift = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero() * LIFT;
                let p = p.map(|p| DVec3::from(hit.world.transform_point((p + lift).to_array())));
                let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero() * side;
                p.map(|p| [p, n])
            };
            known.get(*index).map(|p| p.facets.iter().map(face).collect()).unwrap_or_default()
        }
    }
}
/// The line under a place of the screen, from the near side on
fn ray(m: Mat4, p: V2) -> [DVec3; 2] {
    let back = m.inverse();
    // With perspective a depth of 1 is infinitely far away.
    let [a, b] = [0., 0.5].map(|z| back.project_point3(p.extend(z)).as_dvec3());
    [a, b - a]
}

impl Selection {
    fn source(&self) -> &Picked {
        self.source.as_ref().unwrap_or(&self.feature)
    }
    /// `SelectedFeatures::Item::operator==`
    fn same(&self, other: &Self) -> bool {
        self.center == other.center && self.source().same(other.source()) && self.feature.same(&other.feature)
    }
    /// `is_feature_with_center`
    fn has_center(&self) -> bool {
        !matches!(self.feature, Picked::Point(_)) && self.feature.middle().is_some()
    }
    /// Takes the feature along to where its part is now: `update_feature_by_tran`. What it came from stays behind, so
    /// that the original then calls an edge a "Point on edge".
    pub(super) fn follow(&mut self, scene: &Scene) {
        let o = &scene.model.objects[self.hit.object];
        let world = o.instances[self.hit.instance].transform.compose(o.volumes[self.hit.volume].transform);
        let by = world.compose(self.hit.world.inverse());
        self.hit.world = world;
        self.source.get_or_insert_with(|| self.feature.clone());
        self.feature.carry(by);
    }
}

impl Gizmo {
    pub(crate) fn measures(&self) -> bool {
        matches!(self.id, "gizmo_measure" | "gizmo_assembly")
    }
    /// Finds what the pointer is over and picks it when it is pressed. Tells whether the press belongs to the tool.
    pub(crate) fn measure_pointer(
        &mut self,
        scene: &Scene,
        camera: &camera::Camera,
        r: &Response,
    ) -> Result<bool, String> {
        let (shift, command, down, pressed) = r
            .ctx
            .input(|i| (i.modifiers.shift, i.modifiers.command, i.pointer.primary_down(), i.pointer.primary_pressed()));
        let was = self.points;
        self.points = shift;
        if self.scaling.is_some() {
            return Ok(false);
        }
        if down && !pressed {
            return Ok(self.pressed);
        }
        self.pressed = false;
        let m = camera.matrix(V2::new(r.rect.width(), r.rect.height()));
        self.aim = Default::default();
        let Some(pos) = r.hover_pos() else { return Ok(false) };
        let p = ndc(r.rect, pos);
        let hit = pick(scene, m, p).filter(|h| scene.selected.contains(&h.object));
        self.over(scene, hit, ray(m, p), camera.zoom)?;
        if was != shift {
            r.ctx.request_repaint();
        }
        if !pressed || command {
            return Ok(false);
        }
        self.pressed = self.press();
        Ok(self.pressed)
    }
    /// Notes what is under the pointer.
    pub(super) fn over(&mut self, scene: &Scene, hit: Option<Hit>, ray: [DVec3; 2], zoom: f64) -> Result<(), String> {
        self.aim = Default::default();
        let depth = |p: DVec3| (p - ray[0]).dot(ray[1]);
        let surface = hit.map_or(f64::MAX, |h| depth(h.world.transform_point(h.local).into()));
        let balls = self.picks.iter().enumerate().filter_map(|(i, p)| {
            let at = cast(&ball(p.feature.middle()?.into(), BALL / zoom), ray)?;
            Some((i, depth(at))).filter(|b| b.1 < surface)
        });
        self.aim.ball = balls.min_by(|a, b| a.1.total_cmp(&b.1)).map(|b| b.0);
        let Some(hit) = hit.filter(|_| self.aim.ball.is_none()) else { return Ok(()) };
        let known = patches(&scene.model.objects[hit.object].volumes[hit.volume].mesh);
        let known = known.as_ref().as_ref().map_err(|e| *e)?;
        let faces = self.id == "gizmo_assembly" && self.assembly_mode == 0;
        let Some(feature) = measure::pick(known, hit.face, hit.local, hit.world, faces)? else {
            return Ok(());
        };
        if matches!(&feature, Picked::Plane { origin, .. } if !DVec3::from(*origin).is_finite()) {
            return Err("The selected plane has an open boundary".into());
        }
        let fits = self.id != "gizmo_assembly"
            || match feature {
                Picked::Plane { .. } => faces || self.points,
                Picked::Edge(..) => !faces && self.points,
                _ => !faces,
            };
        if !fits {
            return Ok(());
        }
        if self.points {
            let at = || cast(&solid(&feature, &hit, scene, zoom), ray);
            self.aim.point = match &feature {
                Picked::Point(p) => Some((*p).into()),
                Picked::Edge(e, _) => at().map(|p| {
                    let [a, b] = e.map(DVec3::from);
                    a + (b - a) * (p - a).dot(b - a) / (b - a).length_squared()
                }),
                Picked::Plane { .. } => at(),
                Picked::Circle { center, normal, radius } => at().map(|p| {
                    let (c, n) = (DVec3::from(*center), DVec3::from(*normal));
                    c + (p - c - n * n.dot(p - c)).normalize_or_zero() * *radius
                }),
            };
        }
        self.aim.feature = Some((hit, feature));
        Ok(())
    }
    /// What a press would pick: `detect_current_item`.
    fn aimed(&self) -> Option<Selection> {
        if let Some(p) = self.aim.ball.and_then(|i| self.picks.get(i)) {
            let Some(center) = p.feature.middle().filter(|_| p.has_center()) else { return Some(p.clone()) };
            let source = Some(p.feature.clone());
            return Some(Selection { hit: p.hit, feature: Picked::Point(center), source, center: true });
        }
        let (hit, feature) = self.aim.feature.clone()?;
        if !self.points || matches!(feature, Picked::Point(_)) {
            return Some(Selection { hit, feature, source: None, center: false });
        }
        let at = Picked::Point(self.aim.point?.to_array());
        Some(Selection { hit, feature: at, source: Some(feature), center: false })
    }
    /// `GLGizmoMeasure::on_mouse` for the left button
    pub(super) fn press(&mut self) -> bool {
        let Some(item) = self.aimed() else { return self.aim.feature.is_some() };
        self.wrong_feature = self.id == "gizmo_assembly"
            && if self.assembly_mode == 0 {
                !matches!(item.feature, Picked::Plane { .. })
            } else {
                !matches!(item.feature, Picked::Point(_) | Picked::Circle { .. })
            };
        if self.wrong_feature {
            return true;
        }
        if self.picks.first().is_some_and(|p| p.same(&item)) {
            self.reset_pick(0);
            return true;
        }
        // From a feature to its center, and back
        let switch = self.picks.iter().position(|p| {
            if item.center {
                item.source().same(&p.feature)
            } else {
                item.has_center() && p.center && p.source().same(&item.feature)
            }
        });
        if let Some(i) = switch {
            self.picks[i] = item;
        } else if self.picks.get(1).is_some_and(|p| p.same(&item)) {
            self.reset_pick(1);
        } else {
            self.picks.truncate(1);
            self.picks.push(item);
            self.promoted &= self.picks.len() < 2;
        }
        true
    }
    /// The features under the pointer and the selected ones, over all parts.
    pub(crate) fn measure_faces(&self, scene: &Scene, camera: &camera::Camera) -> Vec<Corner> {
        let (turn, zoom) = (camera.rotation(), camera.zoom);
        let mut out = vec![];
        let mut add = |solid: Solid, colour: Vec3, hovered: bool| {
            out.extend(solid.iter().flatten().map(|[p, n]| {
                let [shown, shine] =
                    grabber::light(turn.transform_vector3(n.as_vec3()), if hovered { 0.5 } else { 0.25 });
                let [r, g, b] = (colour * shown + shine).to_array();
                [p.x as f32, p.y as f32, p.z as f32, r, g, b, 5., 0., 1.]
            }));
        };
        let mut show = |feature: &Picked, hit: &Hit, colours: [Option<Vec3>; 2], hovered: bool| {
            if let Some(colour) = colours[0] {
                add(solid(feature, hit, scene, zoom), colour, hovered);
            }
            if let (Some(colour), Some(center)) = (colours[1], feature.middle())
                && !matches!(feature, Picked::Point(_))
            {
                add(ball(center.into(), BALL / zoom), colour, hovered);
            }
        };
        let first = self.picks.first();
        let over = self.aim.feature.as_ref();
        // `hover_selection_color` and `hovering_color`
        let again = !self.points && first.zip(over).is_some_and(|(p, (_, f))| p.feature.same(f));
        let next = CHOSEN[usize::from(first.is_some() && !again)];
        let shade = if self.points { OVER } else { next };
        if let Some((hit, f)) = over {
            let colours = if let Some(p) = self.picks.iter().find(|p| p.feature.same(f)) {
                if p.center { [NEUTRAL, shade] } else { [shade, NEUTRAL] }
            } else if let Some(i) = self.picks.iter().position(|p| p.center && p.source().same(f)) {
                [CHOSEN[i], NEUTRAL]
            } else if matches!(f, Picked::Point(_)) {
                [next; 2]
            } else {
                [shade; 2]
            };
            show(f, hit, colours.map(Some), true);
            if let Some(p) = self.aim.point.filter(|_| !matches!(f, Picked::Point(_))) {
                show(&Picked::Point(p.to_array()), hit, [Some(next); 2], true);
            }
        }
        for (i, p) in self.picks.iter().enumerate().filter(|(_, p)| !over.is_some_and(|(_, f)| p.feature.same(f))) {
            let hovered = self.aim.ball == Some(i);
            if hovered && (p.center || p.has_center()) {
                show(p.source(), &p.hit, [NEUTRAL, CHOSEN[i]].map(Some), true);
            } else {
                show(&p.feature, &p.hit, [CHOSEN[i], NEUTRAL].map(Some), hovered);
            }
        }
        out
    }
    /// Draws the lines and the numbers of a measurement. Tells where the distance is, and its length.
    pub(crate) fn draw_dimensions(
        &self,
        ui: &Ui,
        m: Mat4,
        zoom: f64,
        (rect, unit): (Rect, &str),
    ) -> Option<(Pos2, f64)> {
        let painter = ui.painter_at(rect);
        let (first, second) = (self.picks.first()?, self.picks.get(1));
        let alone = match &first.feature {
            Picked::Circle { center, .. } => Feature::Point(*center),
            _ => Feature::Point([0.; 3]),
        };
        if second.is_none() && !matches!(first.feature, Picked::Circle { .. }) {
            return None;
        }
        let (a, b) = (first.feature.feature(), second.map_or(alone, |p| p.feature.feature()));
        let result = measure::measure(a, b, true).ok()?;
        let place = |p: DVec3| project(m, rect, p);
        let line = |a: Pos2, b: Pos2, colour: Color32| painter.line_segment([a, b], Stroke::new(1., colour));
        let white = |points: Vec<Pos2>| {
            painter.add(Shape::convex_polygon(points, Color32::WHITE, Stroke::NONE));
        };
        if let Some(angle) = result.angle.filter(|a| a.radians.abs() >= 1e-4 && a.radius.abs() >= 1e-4) {
            let [e, f] = angle.edges.map(|e| e.map(DVec3::from));
            let center = DVec3::from(angle.center);
            let (u, v) = ((e[1] - e[0]).normalize_or_zero(), (f[1] - f[0]).normalize_or_zero());
            let axis = u.cross(v).normalize_or_zero();
            let at = |by: f64| DQuat::from_axis_angle(axis, by) * u * angle.radius;
            let steps = ((64. * angle.radians / PI) as usize).max(2);
            let arc = (0..=steps).map(|i| place(center + at(angle.radians * i as f64 / steps as f64))).collect();
            painter.line(arc, Stroke::new(1., Color32::WHITE));
            for (by, sign) in [(0., -1.), (angle.radians, 1.)] {
                let out = at(by);
                let along = axis.cross(out).normalize_or_zero() * sign * ARROW[1] / zoom;
                let side = out.normalize_or_zero() * ARROW[0] / 2. / zoom;
                let tip = center + out;
                white([tip, tip - along + side, tip - along - side].map(place).into());
            }
            let gap = (center - e[0]).length();
            if gap > 1e-4 && (center - e[0]).dot(e[1] - e[0]) < 0. {
                line(place(center), place(center + u * gap), LIGHT_GRAY);
            }
            let gap = (center - f[0]).length();
            if gap > 1e-4 {
                let edges = matches!((a, b), (Feature::Edge(_), Feature::Edge(_)));
                let long = if angle.coplanar && !edges { gap } else { angle.radius };
                line(place(center), place(center + v * long), LIGHT_GRAY);
            }
            let text = format!("{:.3}°", angle.radians.to_degrees());
            tag(ui, &painter, place(center + at(angle.radians / 2.)), vec2(20., 10.), &text);
        }
        let distance = result.infinite.or(result.strict)?;
        let [from, to] = [distance.from, distance.to].map(DVec3::from);
        if let (Feature::Point(_), Feature::Edge(e)) | (Feature::Edge(e), Feature::Point(_)) = (a, b) {
            let e = e.map(DVec3::from);
            let foot = result.infinite.map(|d| if matches!(a, Feature::Point(_)) { to } else { DVec3::from(d.from) });
            if let Some(foot) = foot {
                let before = (foot - e[0]).dot(e[1] - e[0]) < -1e-4;
                if before || (foot - e[0]).length() > (e[1] - e[0]).length() {
                    line(place(e[usize::from(!before)]), place(foot), LIGHT_GRAY);
                }
            }
        }
        let arrow = |a: DVec3, b: DVec3, length: f64, colour: Color32, both: bool| {
            let (p, q) = (place(a), place(b));
            let along = (q - p).normalized();
            if (b - a).length_squared() < 1e-6 || length.abs() < 1e-3 || p.distance(q) < 1e-6 {
                return false;
            }
            let high = ARROW[1] as f32;
            // Where the arrows do not fit in between, they point from outside.
            let (out, turn) = if p.distance(q) < 2. * high { (2. * high, -1.) } else { (0., 1.) };
            line(p - along * out, q + along * out, colour);
            for (tip, sign) in [(p, -turn), (q, turn)].into_iter().skip(usize::from(!both)) {
                let (back, side) = (along * sign * high, along.rot90() * (ARROW[0] / 2.) as f32);
                white(vec![tip, tip - back + side, tip - back - side]);
            }
            true
        };
        if second.is_some() && !(self.id == "gizmo_assembly" && self.assembly_mode == 0) {
            let x = DVec3::new(to.x, from.y, from.z);
            let y = DVec3::new(to.x, to.y, from.z);
            arrow(from, x, x.x - from.x, Color32::RED, false);
            arrow(x, y, y.y - x.y, Color32::GREEN, false);
            arrow(y, to, to.z - y.z, Color32::BLUE, false);
        }
        if !arrow(from, to, distance.length, Color32::WHITE, true) {
            return None;
        }
        let middle = place(from) + (place(to) - place(from)) / 2.;
        if self.scaling.is_none() {
            let text = format!("{:.3} {unit}", self.units.convert(distance.length));
            tag(ui, &painter, middle, vec2(1., 1.), &text);
        }
        Some((middle, distance.length))
    }
}
/// The place of the text in a window without decoration that stands on a point
fn stand(at: Pos2, pad: Vec2) -> Pos2 {
    // `WindowMinSize`
    let high = (FONT + 6. + 2. * pad.y).max(32.);
    pos2(at.x, at.y - high).floor() + pad
}
fn tag(ui: &Ui, painter: &Painter, at: Pos2, pad: Vec2, text: &str) {
    // `BringWindowToDisplayFront`
    let painter = painter.clone().with_layer_id(LayerId::new(Order::Foreground, Id::new("measured")));
    let at = stand(at, pad);
    let wide = crate::panel::width(ui, text);
    let back = Rect::from_min_max(at + vec2(-4., 3.), at + vec2(wide + 8., FONT + 6.));
    painter.rect_filled(back, 0., Color32::from_white_alpha(128));
    let ink = crate::panel::ink(look::Look::of(ui));
    let font = FontId::proportional(crate::panel::TEXT);
    painter.text(at + vec2(4., 4. + FONT / 2.), Align2::LEFT_CENTER, text, font, ink);
}

impl App {
    /// The button beside a distance that asks for a new one, and the question: `distance_popup`.
    pub(super) fn scale_to(&mut self, ui: &Ui, g: &mut Gizmo, rect: Rect, (at, length): (Pos2, f64)) {
        let ctx = ui.ctx();
        let old = g.units.convert(length);
        let number = format!("{old:.3}");
        let Some(mut text) = g.scaling.take() else {
            // The button goes for parts of one body.
            if g.picks.iter().any(|p| p.hit.key() != g.picks[0].hit.key()) {
                return;
            }
            let unit = self.tr(if g.units.0 { "in" } else { "mm" });
            let wide = crate::panel::width(ui, &format!("{number} {unit}"));
            let place = stand(at, vec2(1., 1.)) + vec2(4. + wide + 8., 0.);
            let (icon, tip) = (self.icon("edit_button"), self.tr("Edit to scale"));
            if im::bare(ctx, "distance", place, |im| im.glyph("scale", icon, &tip)).clicked() {
                g.scaling = Some(number);
                ctx.request_repaint();
            }
            return;
        };
        let wide = 20. + crate::panel::width(ui, &number);
        let (all, cancel) = (self.tr("Scale all"), self.tr("Cancel"));
        let (enter, escape) = ctx.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        let (apply, close) = im::bare(ctx, "distance_popup", at - vec2(-1., 25.), |im| {
            // `ImGuiCol_ModalWindowDimBg`
            let dim = Color32::from_rgba_unmultiplied(204, 204, 204, 89);
            im.ui.painter().with_clip_rect(rect).rect_filled(rect, 0., dim);
            im.entry("distance", &mut text, wide);
            im.same_line(0.);
            let apply = im.answer(&all, true).clicked();
            im.same_line(0.);
            (apply, im.answer(&cancel, false).clicked())
        });
        if escape || close {
        } else if !(apply || enter) {
            g.scaling = Some(text);
        } else if let Some(new) = text.trim().parse::<f64>().ok().filter(|&new| new > 0. && new != old) {
            let grown = self.editor.edit(|s| {
                let places = s.places().ok_or("Nothing is selected")?;
                s.resize(&places, [new / old; 3], DVec3::ZERO, crate::manipulation::Space::World);
                s.land(&places, crate::scene::Tool::Scale);
                Ok(())
            });
            match grown {
                Ok(()) => g.picks.iter_mut().for_each(|p| p.follow(&self.editor.scene)),
                Err(e) => self.message = e,
            }
            self.view = None;
        }
        ctx.request_repaint();
    }
}
