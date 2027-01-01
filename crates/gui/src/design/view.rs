//! DesignCanvas: the bed, the bodies, the reference planes and the open sketch.
use super::*;
use crate::camera::{Camera, Fit};
use glam::{DVec3 as W, Vec2 as V2, Vec3};
use orca_cad::{SketchConstraintType as Constraint, SketchPlane, inference};
use session::{Mode, Quote, Target};

#[derive(Default)]
pub(super) struct State {
    pub camera: Camera,
    /// The camera has had its first look at the bed.
    framed: bool,
    drawn: Option<std::sync::Arc<crate::render::View>>,
    of: (u64, u64, bool),
    /// The bodies in the picture.
    bodies: usize,
    /// Counts what changes the picture without changing the project.
    pub stamp: u64,
    /// The box around the bodies on show, for the fitted view.
    shown: Option<(Vec3, Vec3)>,
    size: V2,
}

const ORANGE: Color32 = Color32::from_rgb(255, 140, 26);
const PICKED: Color32 = Color32::from_rgb(77, 200, 255);
const HELD: Color32 = Color32::from_rgb(102, 230, 170);
/// The banner over an open sketch.
const BANNER: Color32 = Color32::from_rgb(0, 122, 112);
/// `body_palette`
const BODIES: [[f32; 3]; 6] = [
    [0.86, 0.66, 0.20],
    [0.84, 0.42, 0.66],
    [0.45, 0.78, 0.42],
    [0.86, 0.45, 0.40],
    [0.70, 0.52, 0.86],
    [0.90, 0.70, 0.35],
];

/// The plane of the choice that a ray meets first: XY, XZ or YZ.
fn base_squares(centre: [f64; 3], half: f64) -> [SketchPlane; 3] {
    [0, 1, 2].map(|i| {
        let mut plane = planes::plane(i);
        plane.origin = centre;
        planes::square(plane, i, half)
    })
}

fn world(plane: &SketchPlane, [x, y]: [f64; 2]) -> Vec3 {
    (W::from(plane.origin) + W::from(plane.x_axis) * x + W::from(plane.y_axis) * y).as_vec3()
}

/// The point of the plane under a ray.
fn meet(plane: &SketchPlane, from: Vec3, to: Vec3) -> Option<[f64; 2]> {
    let [o, u, v] = [plane.origin, plane.x_axis, plane.y_axis].map(W::from);
    let n = u.cross(v);
    let dir = (to - from).as_dvec3();
    let along = n.dot(dir);
    if along.abs() < 1e-9 {
        return None;
    }
    let hit = from.as_dvec3() + dir * (n.dot(o - from.as_dvec3()) / along) - o;
    Some([hit.dot(u), hit.dot(v)])
}

/// What a sketch draws: its curves, each with whether it is construction.
fn outlines(f: &Feature) -> Vec<(Vec<[f64; 2]>, bool)> {
    if !f.imported_regions.is_empty() {
        return orca_cad::import::transform(&f.imported_regions, f.import_offset, [f.import_scale_x, f.import_scale_y])
            .into_iter()
            .flatten()
            .map(|mut ring| {
                ring.extend(ring.first().copied());
                (ring, false)
            })
            .collect();
    }
    if !f.entities.is_empty() {
        return f
            .entities
            .iter()
            .map(|e| {
                let points = match e.kind {
                    EntityType::Line => vec![e.p0, e.p1],
                    EntityType::Point => vec![e.p0],
                    EntityType::Circle => (0..=72)
                        .map(|i| {
                            let (y, x) = (f64::from(i) * std::f64::consts::TAU / 72.).sin_cos();
                            [e.center[0] + e.radius * x, e.center[1] + e.radius * y]
                        })
                        .collect(),
                    EntityType::BSpline => spline(&e.ctrl),
                    _ => tools::curve(e),
                };
                (points, e.construction)
            })
            .collect();
    }
    let ring = if !f.profile.points.is_empty() {
        f.profile.points.clone()
    } else if f.shape == SketchShape::Circle {
        (0..72)
            .map(|i| {
                let (y, x) = (f64::from(i) * std::f64::consts::TAU / 72.).sin_cos();
                [f.radius * x, f.radius * y]
            })
            .collect()
    } else {
        let (x, y) = (f.width / 2., f.height / 2.);
        vec![[-x, -y], [x, -y], [x, y], [-x, y]]
    };
    let mut ring = ring;
    ring.extend(ring.first().copied());
    vec![(ring, false)]
}

/// A curve from the first control point to the last that the others pull.
fn spline(ctrl: &[[f64; 2]]) -> Vec<[f64; 2]> {
    (0..=64)
        .map(|i| {
            let t = f64::from(i) / 64.;
            let mut p = ctrl.to_vec();
            for n in (1..p.len()).rev() {
                for k in 0..n {
                    p[k] = [p[k][0] + (p[k + 1][0] - p[k][0]) * t, p[k][1] + (p[k + 1][1] - p[k][1]) * t];
                }
            }
            p.first().copied().unwrap_or_default()
        })
        .collect()
}

/// The closed loop that the lines of a sketch make, for the tint inside it.
fn loop_of(f: &Feature) -> Option<Vec<[f64; 2]>> {
    if f.entities.is_empty() {
        return outlines(f).into_iter().next().map(|(ring, _)| ring);
    }
    let real: Vec<_> = f.entities.iter().filter(|e| !e.construction).collect();
    if let [e] = real.as_slice()
        && matches!(e.kind, EntityType::Circle | EntityType::Ellipse)
    {
        return outlines(f).into_iter().find(|(_, c)| !c).map(|(ring, _)| ring);
    }
    let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6;
    let mut ring = vec![real.first()?.p0, real.first()?.p1];
    let mut used = vec![false; real.len()];
    used[0] = true;
    for _ in 1..real.len() {
        let end = *ring.last()?;
        let (i, next) = real.iter().enumerate().find_map(|(i, e)| {
            (!used[i] && e.kind == EntityType::Line).then_some(())?;
            if near(e.p0, end) { Some((i, e.p1)) } else { near(e.p1, end).then_some((i, e.p0)) }
        })?;
        used[i] = true;
        ring.push(next);
    }
    near(*ring.first()?, *ring.last()?).then_some(ring)
}

/// The bodies as triangles, and the lines where their faces turn.
/// `design_selection_color`
const SELECTION: Color32 = Color32::from_rgb(51, 217, 255);

fn surfaces(
    bodies: &[(Body, orca_cad::Topology)],
    shown: &[bool],
    alpha: f32,
    picked: &pick::Solid,
) -> Vec<crate::render::DesignFace> {
    let mut faces = vec![];
    for (n, (body, topology)) in bodies.iter().enumerate() {
        if !shown.get(n).copied().unwrap_or(true) {
            continue;
        }
        let color = Vec3::from_array(BODIES[n % BODIES.len()]);
        for (i, t) in body.triangles.iter().enumerate() {
            let lit = match *picked {
                pick::Solid::Body(b) => b == n,
                pick::Solid::Face(b, f) => b == n && topology.face_of[i] == f,
                _ => false,
            };
            let color = if lit { Vec3::new(0.20, 0.85, 1.) } else { color };
            faces.push((t.map(|i| W::from(body.vertices[i as usize]).as_vec3()), color, alpha));
        }
    }
    faces
}

struct Screen {
    rect: Rect,
    m: glam::Mat4,
}

impl Screen {
    fn at(&self, p: Vec3) -> Pos2 {
        let q = self.m.project_point3(p);
        self.rect.center() + vec2(q.x, -q.y) * self.rect.size() * 0.5
    }
    fn ray(&self, p: Pos2) -> (Vec3, Vec3) {
        let at = (p - self.rect.center()) / self.rect.size();
        crate::prime_tower::ray(self.m, V2::new(2. * at.x, -2. * at.y))
    }
    fn on(&self, plane: &SketchPlane, p: Pos2) -> Option<[f64; 2]> {
        let (a, b) = self.ray(p);
        meet(plane, a, b)
    }
    fn draw(&self, painter: &Painter, plane: &SketchPlane, f: &Feature, stroke: Stroke, fill: Option<Color32>) {
        if let Some(fill) = fill
            && let Some(ring) = loop_of(f)
        {
            let points: Vec<Pos2> = ring.iter().map(|&p| self.at(world(plane, p))).collect();
            let flat: Vec<[f32; 2]> = points.iter().map(|p| [p.x, p.y]).collect();
            let mut mesh = Mesh::default();
            for p in &points {
                mesh.colored_vertex(*p, fill);
            }
            for t in ears(&flat) {
                mesh.add_triangle(t[0], t[1], t[2]);
            }
            painter.add(Shape::mesh(mesh));
        }
        for (i, (points, construction)) in outlines(f).into_iter().enumerate() {
            let points: Vec<Pos2> = points.iter().map(|&p| self.at(world(plane, p))).collect();
            let stroke = if f.entities.get(i).is_some_and(|e| e.kind == EntityType::Point) {
                painter.circle_filled(points[0], 3., stroke.color);
                continue;
            } else if construction {
                painter.extend(Shape::dashed_line(&points, Stroke::new(1., PICKED), 6., 4.));
                continue;
            } else {
                stroke
            };
            painter.add(Shape::line(points, stroke));
        }
    }
}

/// Triangles of a simple polygon.
fn ears(points: &[[f32; 2]]) -> Vec<[u32; 3]> {
    let cross = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let mut left: Vec<u32> = (0..points.len().saturating_sub(1) as u32).collect();
    let area: f32 = (0..left.len()).map(|i| cross([0., 0.], points[i], points[(i + 1) % left.len()])).sum();
    let mut out = vec![];
    while left.len() > 2 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let [a, b, c] = [(i + n - 1) % n, i, (i + 1) % n].map(|k| points[left[k] as usize]);
            cross(a, b, c) * area > 0.
                && !left.iter().any(|&k| {
                    let p = points[k as usize];
                    p != a
                        && p != b
                        && p != c
                        && [cross(a, b, p), cross(b, c, p), cross(c, a, p)].iter().all(|v| v * area >= 0.)
                })
        });
        let Some(i) = ear else { break };
        out.push([left[(i + n - 1) % n], left[i], left[(i + 1) % n]]);
        left.remove(i);
    }
    out
}

impl App {
    /// The centre of the bed, where the planes of a new design go through.
    pub(super) fn design_origin(&self, d: &Document) -> [f64; 3] {
        if d.recipe.features.is_empty() {
            let [x, y, _] = self.editor.scene.center();
            [x, y, 0.]
        } else {
            d.origin
        }
    }

    pub(super) fn design_view(&mut self, name: &str) {
        let size = self.design.view.size;
        self.design.view.camera.select_view(name, &mut self.desktop);
        match self.design.view.shown {
            // `GLCanvas3D::zoom_to_volumes`
            Some((low, high)) => self.design.view.camera.show_box((low + high) / 2., high - low, size),
            None => self.design.view.camera.fit(Fit::Bed, size, &self.editor.scene),
        }
    }

    /// Looks straight at the plane of the open sketch.
    pub(super) fn look_normal(&mut self) -> bool {
        let Some(f) = &self.design.draft else { return false };
        let n = W::from(f.plane.normal).as_vec3().normalize_or(Vec3::Z);
        self.design.view.camera.turn_to(n, &mut self.desktop);
        true
    }

    pub(super) fn design_canvas(
        &mut self,
        ui: &mut Ui,
        rs: Option<&eframe::egui_wgpu::RenderState>,
        d: &Document,
        bodies: &Result<Vec<Body>, &'static str>,
    ) -> Result<(), String> {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, Sense::click_and_drag());
        if rect.width() < 1. || rect.height() < 1. {
            return Ok(());
        }
        let size = V2::new(rect.width(), rect.height());
        self.design.view.size = size;
        if !std::mem::replace(&mut self.design.view.framed, true) {
            self.design.view.camera.select_view("view_cad_iso", &mut self.desktop);
            self.design.view.camera.fit(Fit::Bed, size, &self.editor.scene);
            // The original's Design camera opens closer than `zoom_to_bed`.
            self.design.view.camera.zoom *= 1.4;
        }
        let camera = &mut self.design.view.camera;
        if camera.step_turn() {
            ui.ctx().request_repaint();
        }
        let screen = Screen { rect, m: camera.matrix(size) };
        let preview = self.card_preview(d);
        let alpha = if preview.is_some() { 0.75 } else { 1. };
        // Not computed from `d` here: a key may have changed the project in this frame.
        let made = self.design.built.as_ref().map(|(_, built)| built.clone());
        let Some(shown) = preview.or(made) else { return Ok(()) };
        let shapes = self.design_shapes(&shown);
        let taken = self.design_pointer(ui, &response, &screen, d, &shapes)?;
        let camera = &mut self.design.view.camera;
        if !taken && response.dragged() {
            camera.drag(&response, &mut self.desktop);
        }
        let fit = camera.bed_zoom(size, &self.editor.scene);
        camera.scroll(ui, &response, 0.2 * fit, &self.desktop);
        let screen = Screen { rect, m: camera.matrix(size) };

        let picked = self.design.solid.clone();
        let faces = surfaces(&shapes, &self.design.body_visible, alpha, &picked);
        ui.painter().rect_filled(rect, 0., look::Look::of(ui).canvas);
        if let Some(rs) = rs {
            let key =
                (self.editor.revision + self.editor.recipes.revision, self.design.view.stamp, !self.design.bed_hidden);
            let state = &mut self.design.view;
            let which = std::sync::Arc::as_ptr(&shapes) as usize;
            if state.drawn.is_none() || state.of != key || state.bodies != which {
                state.drawn =
                    Some(std::sync::Arc::new(crate::render::View::design(rs, &self.editor.scene, key.2, &faces)));
                state.of = key;
                state.bodies = which;
            }
            if let Some(view) = &state.drawn {
                let shown = crate::render::Shown { grid: true, axes: false, overhangs: None };
                view.paint(
                    rs,
                    ui.painter(),
                    rect,
                    screen.m,
                    crate::render::Extra {
                        section: self.design.section.map(files::Cut::plane),
                        shown,
                        ..Default::default()
                    },
                );
            }
        }
        let painter = ui.painter_at(rect);
        self.solid_lines(&painter, &screen, &shapes);
        self.design_overlays(&painter, &screen, d, &response);
        self.design_navigator(ui, rect);
        self.design_status(ui, rect, d, bodies.as_ref().is_ok_and(|b| !b.is_empty()));
        self.design_banner(ui, rect, d);
        self.design_entry(ui, &screen)?;
        self.design_menu(&response, d, bodies)
    }

    fn design_navigator(&mut self, ui: &mut Ui, rect: Rect) {
        if !self.desktop.shown("show_3d_navigator") {
            return;
        }
        std::mem::swap(&mut self.camera, &mut self.design.view.camera);
        self.navigator(ui, Rect::from_min_size(rect.left_bottom() - vec2(0., 128.), Vec2::splat(128.)));
        std::mem::swap(&mut self.camera, &mut self.design.view.camera);
    }

    fn design_status(&mut self, ui: &mut Ui, rect: Rect, d: &Document, solid: bool) {
        let mut text = self.design.status.clone();
        if let Some(f) = &self.design.draft {
            let mode = self.design.session.mode;
            let step = if mode.edits() { self.design.session.op.step(mode) } else { self.design.session.points.len() };
            let picks = self.design.selection.len();
            if !self.design.failed {
                text = if mode == Mode::Select && picks > 0 {
                    let (one, many) = (
                        "%d selected  ·  Del removes it  ·  Shift-click adds  ·  double-click takes the whole loop",
                        "%d selected  ·  Del removes them  ·  Shift-click adds  ·  double-click takes the whole loop",
                    );
                    self.cat.plural(one, many, picks as u32).replace("%d", &picks.to_string())
                } else if mode == Mode::Select && f.entities.is_empty() && !text.is_empty() {
                    text
                } else {
                    self.tr(mode.prompt(step, picks))
                };
                if mode != Mode::Select && step == 0 && picks == 0 {
                    text += &self.tr("  ·  Esc goes back to Select");
                }
            }
        } else if self.design.session.choosing {
            text = self.tr("Click a reference plane or a flat face to sketch on it — Esc cancels");
        } else if text.is_empty() {
            text = if d.recipe.features.is_empty() {
                self.tr("Nothing yet — import a STEP or a mesh from the toolbar,\nor press Sketch and click a reference plane to start a sketch.")
            } else {
                self.tr("No solid yet — select a sketch and right-click it to Extrude.")
            };
            if !d.recipe.features.is_empty() && solid {
                return;
            }
        }
        let color = if self.design.failed { Color32::from_rgb(235, 110, 110) } else { look::Look::of(ui).text };
        let width = (rect.width() - 190.).max(120.);
        let galley = ui.painter().layout(text, FontId::proportional(look::TEXT), color, width);
        let at = Rect::from_min_size(
            pos2(rect.left() + 180., rect.bottom() - galley.size().y - 28.),
            galley.size() + vec2(16., 16.),
        );
        ui.painter().rect_filled(at, 4., look::Look::of(ui).panel);
        ui.painter().galley(at.min + vec2(8., 8.), galley, color);
    }

    fn design_banner(&mut self, ui: &mut Ui, rect: Rect, d: &Document) {
        if self.design.draft.is_none() {
            return;
        }
        let number = self.design.session.index.unwrap_or(d.recipe.features.len()) + 1;
        let text = self
            .tr("Editing: Sketch %d   ·   N = look normal to the plane   ·   Confirm or Cancel in the toolbar")
            .replace("%d", &number.to_string());
        let bar = Rect::from_min_size(rect.min, vec2(rect.width(), 31.));
        ui.painter().rect_filled(bar, 0., BANNER);
        ui.painter_at(rect).text(
            bar.left_center() + vec2(6., 0.),
            Align2::LEFT_CENTER,
            text,
            look::bold(ui, look::TEXT),
            Color32::WHITE,
        );
    }

    /// The pointer on the canvas. True when it is not the camera's.
    fn design_pointer(
        &mut self,
        ui: &Ui,
        r: &Response,
        screen: &Screen,
        d: &Document,
        shapes: &[(Body, orca_cad::Topology)],
    ) -> Result<bool, String> {
        let pointer = r.interact_pointer_pos().or(r.hover_pos());
        if self.design.draft.is_none() && self.design.card.is_none() {
            self.pick_solid(ui, r, screen, shapes);
        }
        if self.design.session.choosing {
            if r.clicked()
                && let Some(p) = pointer
            {
                // A flat face is a plane to sketch on, and it beats the planes behind it.
                if self.design.solid.body().is_some() {
                    self.sketch_on_face(d);
                    return Ok(false);
                }
                let half = self.plane_half();
                let squares = base_squares(self.design_origin(d), half);
                let (a, b) = screen.ray(p);
                let dir = (b - a).as_dvec3().normalize_or_zero();
                if let Some(i) = planes::pick(&squares, half, a.as_dvec3(), dir) {
                    self.sketch_on(d, i);
                }
            }
            return Ok(false);
        }
        let Some(plane) = self.design.draft.as_ref().map(|f| f.plane.clone()) else { return Ok(false) };
        let Some(p) = pointer else { return Ok(false) };
        let Some(at) = screen.on(&plane, p) else { return Ok(false) };
        // Eight pixels, in the units of the sketch.
        let tolerance = screen.on(&plane, p + vec2(8., 0.)).map_or(1., |b| (b[0] - at[0]).hypot(b[1] - at[1]));
        let mode = self.design.session.mode;
        if mode == Mode::Select {
            if r.drag_started_by(PointerButton::Primary)
                && let Some(from) = ui.input(|i| i.pointer.press_origin()).and_then(|p| screen.on(&plane, p))
            {
                self.design.grab(from, tolerance);
            }
            if self.design.session.grabbed.is_some() {
                if r.dragged_by(PointerButton::Primary) {
                    self.design.pull(at);
                }
                if r.drag_stopped() {
                    self.design.session.grabbed = None;
                }
                return Ok(true);
            }
            if r.clicked() {
                let f = self.design.draft.as_ref();
                let hit = f.and_then(|f| inference::snap(&f.entities, at, tolerance, false)).and_then(|s| s.entity);
                let f = self.design.draft.clone().unwrap_or_default();
                let quote = self
                    .design
                    .session
                    .quotes
                    .iter()
                    .copied()
                    .find(|q| quote_place(&f, *q).is_some_and(|c| screen.at(world(&plane, c)).distance(p) < 30.));
                if let Some(badge) = self.design.tools.selection.pick(&f, at, tolerance / 8.) {
                    let text = self.tr("Delete constraint");
                    self.design.say(format!("{text}: Del"));
                    self.design.selection.clear();
                    let _ = badge;
                } else if let Some(quote) = quote {
                    self.design.edit_quote(quote);
                } else {
                    let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                    let picked = &mut self.design.selection;
                    if !add {
                        picked.clear();
                    }
                    if let Some(i) = hit {
                        if let Some(k) = picked.iter().position(|&v| v == i) {
                            picked.remove(k);
                        } else {
                            picked.push(i);
                        }
                    }
                }
            }
            return Ok(false);
        }
        if mode.edits() {
            self.op_pointer(ui, r, screen, &plane, at, tolerance);
            return Ok(self.design.session.pulling);
        }
        if r.secondary_clicked() {
            if !self.design.finish_chain() {
                self.design.session.points.clear();
            }
            return Ok(true);
        }
        if r.clicked() {
            if self.design.session.entry.is_some() {
                let result = self.design.accept_entry();
                self.design_report(result);
            }
            let snapped = self
                .design
                .draft
                .as_ref()
                .and_then(|f| inference::snap(&f.entities, at, tolerance, true))
                .map_or(at, |s| s.point);
            let end = if r.double_clicked() && self.design.finish_chain() { None } else { Some(snapped) };
            if let Some(mut end) = end {
                if matches!(mode, Mode::Line | Mode::Polyline)
                    && let [from] = self.design.session.points[..]
                    && !ui.input(|i| i.modifiers.alt)
                    && let Some(kind) = inference::axis(from, end)
                {
                    let k = usize::from(kind == Constraint::Horizontal);
                    end[k] = from[k];
                }
                self.design.failed = false;
                self.design.place(end, tolerance);
            }
        }
        Ok(false)
    }

    pub(super) fn design_report(&mut self, result: Result<(), &'static str>) {
        if let Err(e) = result {
            let text = self.tr(e);
            self.design.fail(text);
        }
    }

    /// `dbp_half_extent`
    fn plane_half(&self) -> f64 {
        let [w, h, _] = self.editor.scene.plates.size;
        0.08 * w.max(h).max(250.)
    }

    fn design_overlays(&mut self, painter: &Painter, screen: &Screen, d: &Document, r: &Response) {
        let centre = self.design_origin(d);
        // The sketches that no step uses stay in view.
        let used: BTreeSet<i32> =
            d.recipe.features.iter().filter(|f| f.enabled && f.kind != Kind::Sketch).map(|f| f.sketch_ref).collect();
        for (i, f) in d.recipe.features.iter().enumerate() {
            if f.kind != Kind::Sketch
                || !f.enabled
                || self.design.hidden.contains(&i)
                || used.contains(&(i as i32))
                || self.design.session.index == Some(i) && self.design.draft.is_some()
            {
                continue;
            }
            let picked = self.design.row == Some(i);
            let color = if picked { ORANGE } else { Color32::from_gray(200) };
            screen.draw(painter, &f.plane, f, Stroke::new(1.5, color), Some(Color32::from_white_alpha(20)));
        }
        if self.design.draft.is_none() && (self.design.session.choosing || self.design.origin) {
            self.reference_planes(painter, screen, centre, r);
        }
        let Some(f) = self.design.draft.clone() else { return };
        // An empty sketch has no outline; without entities `outlines` draws the old default shapes.
        if !f.entities.is_empty() || !f.profile.points.is_empty() || !f.imported_regions.is_empty() {
            screen.draw(painter, &f.plane, &f, Stroke::new(1.5, ORANGE), Some(Color32::from_white_alpha(20)));
        }
        let at = |p: [f64; 2]| screen.at(world(&f.plane, p));
        for &i in &self.design.selection {
            if let Some((points, _)) = outlines(&f).get(i) {
                painter.add(Shape::line(points.iter().map(|&p| at(p)).collect(), Stroke::new(3., PICKED)));
            }
        }
        for e in &f.entities {
            if matches!(e.kind, EntityType::Line | EntityType::Arc | EntityType::BSpline) {
                for p in [e.p0, e.p1] {
                    painter.circle_filled(at(p), 2.5, Color32::from_rgb(230, 230, 90));
                }
            }
        }
        for (i, place) in tools::badges(&f, 1.).map(|(i, _)| i).zip(badge_places(&f, screen)) {
            let chosen = self.design.tools.selection == tools::Selection::Badge(i);
            badge(painter, place, f.entity_constraints[i].kind, if chosen { ORANGE } else { HELD });
        }
        for &q in &self.design.session.quotes {
            if let (Some(c), Some(value)) = (quote_place(&f, q), q.value(&f)) {
                let text = format!("{value:.2} mm");
                let galley = painter.layout_no_wrap(text, FontId::proportional(look::TEXT), Color32::WHITE);
                let place = Rect::from_center_size(at(c), galley.size() + vec2(8., 4.));
                if let Quote::Length(i) = q
                    && let Some(e) = f.entities.get(i)
                {
                    let off = place.center() - at([(e.p0[0] + e.p1[0]) / 2., (e.p0[1] + e.p1[1]) / 2.]);
                    let [a, b] = [at(e.p0) + off, at(e.p1) + off];
                    let stroke = Stroke::new(1., Color32::from_gray(210));
                    painter.line_segment([a, b], stroke);
                    let along = (b - a).normalized() * 8.;
                    for (tip, back) in [(a, along), (b, -along)] {
                        for side in [0.35, -0.35] {
                            painter
                                .line_segment([tip, tip + eframe::egui::emath::Rot2::from_angle(side) * back], stroke);
                        }
                    }
                }
                painter.rect_filled(place, 2., Color32::from_white_alpha(70));
                painter.galley(place.min + vec2(4., 2.), galley, Color32::WHITE);
            }
        }
        self.op_overlay(painter, screen, &f);
        // The shape that the next click would make.
        if let Some(p) = r.hover_pos()
            && let Some(cursor) = screen.on(&f.plane, p)
            && !self.design.session.points.is_empty()
        {
            let mut points = self.design.session.points.clone();
            points.push(cursor);
            let mode = self.design.session.mode;
            let (sides, around) = self.design.polygon;
            let with = session::With { sides, around, last: f.entities.last() };
            let shape = session::shape(mode, &points, 0, &with)
                .or_else(|| session::shape(Mode::Line, &points[points.len() - 2..], 0, &with));
            if let Some((entities, _)) = shape {
                let ghost = Feature { entities, ..Default::default() };
                screen.draw(painter, &f.plane, &ghost, Stroke::new(1.5, ORANGE), None);
            }
        }
    }

    fn reference_planes(&self, painter: &Painter, screen: &Screen, centre: [f64; 3], r: &Response) {
        let half = self.plane_half();
        let squares = base_squares(centre, half);
        let (from, to) = screen.ray(r.hover_pos().unwrap_or(screen.rect.min));
        let dir = (to - from).as_dvec3().normalize_or_zero();
        let hover = r.hover_pos().and_then(|_| planes::pick(&squares, half, from.as_dvec3(), dir));
        let o = W::from(centre).as_vec3();
        for (axis, color) in [
            (Vec3::X, Color32::from_rgb(235, 71, 71)),
            (-Vec3::Y, Color32::from_rgb(77, 204, 87)),
            (Vec3::Z, Color32::from_rgb(82, 140, 242)),
        ] {
            let end = o + axis * (1.2 * 2.25 * half) as f32;
            painter.extend(Shape::dashed_line(&[screen.at(o), screen.at(end)], Stroke::new(2., color), 9., 3.));
        }
        let (a, b) = screen.ray(screen.rect.center());
        let forward = (b - a).as_dvec3().normalize_or_zero();
        let eye = self.design.view.camera.perspective.then(|| a.as_dvec3() - forward * 1e4);
        let fills = [[77, 140, 242], [89, 204, 115], [235, 107, 107]];
        for piece in planes::ordered(&squares, half, eye, forward) {
            let i = piece.index;
            let [red, green, blue] = if hover == Some(i) { [204; 3] } else { fills[i] };
            let alpha = if hover == Some(i) { 115 } else { 128 };
            let corners = piece.corners.iter().map(|p| screen.at(p.as_vec3())).collect();
            painter.add(Shape::convex_polygon(
                corners,
                Color32::from_rgba_unmultiplied(red, green, blue, alpha),
                Stroke::NONE,
            ));
        }
        for (i, plane) in squares.iter().enumerate() {
            let label = planes::label_box(plane, half);
            let middle = label.iter().copied().sum::<W>() / 4.;
            painter.text(
                screen.at(middle.as_vec3()),
                Align2::CENTER_CENTER,
                planes::NAMES[i],
                FontId::proportional(12.),
                Color32::from_rgb(230, 230, 240),
            );
        }
        painter.circle(screen.at(o), 4.5, Color32::from_gray(235), Stroke::new(1.5, Color32::from_gray(77)));
    }

    /// The field over the dimension that is being typed.
    fn design_entry(&mut self, ui: &mut Ui, screen: &Screen) -> Result<(), String> {
        let Some(f) = self.design.draft.clone() else { return Ok(()) };
        let Some(entry) = &self.design.session.entry else { return Ok(()) };
        let mode = self.design.session.mode;
        let tip = self.design.session.op.handle(mode, &f).map(|(_, tip)| tip.to_array());
        let (title, place) = match &entry.target {
            Target::Op => (op::Op::title(mode), tip),
            Target::Count => ("Copies", tip),
            Target::Quote(q) => (q.title(), quote_place(&f, *q)),
            Target::Constraint(defs) => {
                let kind = defs.first().map(|d| d.kind);
                let title = match kind {
                    Some(Constraint::Angle) => "Angle (°)",
                    Some(Constraint::Radius) => "Radius",
                    Some(Constraint::Diameter) => "Diameter",
                    _ => "Distance",
                };
                let at = defs.first().and_then(|d| f.entities.get(d.ea as usize));
                (title, at.map(|e| if e.kind == EntityType::Line { e.p0 } else { e.center }))
            }
        };
        let title = self.tr(title);
        let at = place.map_or(screen.rect.center(), |p| screen.at(world(&f.plane, p)));
        let at = at.clamp(screen.rect.min + vec2(70., 45.), screen.rect.max - vec2(70., 45.));
        let (mut accept, mut cancel) = (false, false);
        let Some(entry) = &mut self.design.session.entry else { return Ok(()) };
        Area::new(Id::new("design_value")).fixed_pos(at - vec2(65., 33.)).order(Order::Foreground).show(
            ui.ctx(),
            |ui| {
                Frame::new()
                    .fill(look::Look::of(ui).panel)
                    .corner_radius(4)
                    .inner_margin(Margin::symmetric(20, 10))
                    .show(ui, |ui| {
                        ui.label(title);
                        let field = ui.add(TextEdit::singleline(&mut entry.text).desired_width(82.));
                        if std::mem::take(&mut entry.focus) {
                            field.request_focus();
                            crate::controls::select_all(ui, &field, &entry.text);
                        }
                        if field.lost_focus() {
                            cancel = ui.input(|i| i.key_pressed(Key::Escape));
                            accept = ui.input(|i| i.key_pressed(Key::Enter));
                        }
                    });
            },
        );
        if accept {
            let result = self.design.accept_entry();
            self.design_report(result);
        } else if cancel {
            self.design.cancel_entry();
        }
        Ok(())
    }
}

/// Where the label of a quote stands, in the sketch.
fn quote_place(f: &Feature, q: Quote) -> Option<[f64; 2]> {
    let (Quote::Length(i) | Quote::Radius(i) | Quote::Diameter(i)) = q;
    let e = f.entities.get(i)?;
    Some(match q {
        Quote::Length(_) => {
            let [dx, dy] = [e.p1[0] - e.p0[0], e.p1[1] - e.p0[1]];
            let length = dx.hypot(dy).max(1e-9);
            // Beside the line, on its right.
            let off = 0.12 * length.min(150.) + 4.;
            [(e.p0[0] + e.p1[0]) / 2. + dy / length * off, (e.p0[1] + e.p1[1]) / 2. - dx / length * off]
        }
        _ => [e.center[0] + e.radius * 0.7, e.center[1] + e.radius * 0.7],
    })
}

/// The constraint pictures stand beside the middle of their entity, one over the other.
fn badge_places(f: &Feature, screen: &Screen) -> Vec<Pos2> {
    let mut stacked = vec![0; f.entities.len()];
    f.entity_constraints
        .iter()
        .filter_map(|c| {
            let index = c.ea as usize;
            let e = f.entities.get(index)?;
            let mid = match e.kind {
                EntityType::Point => e.p0,
                EntityType::Line | EntityType::BSpline => [(e.p0[0] + e.p1[0]) / 2., (e.p0[1] + e.p1[1]) / 2.],
                _ => e.center,
            };
            stacked[index] += 1;
            Some(screen.at(world(&f.plane, mid)) - vec2(0., 16. * stacked[index] as f32))
        })
        .collect()
}

fn badge(p: &Painter, at: Pos2, kind: Constraint, color: Color32) {
    let stroke = Stroke::new(2., color);
    match kind {
        Constraint::Coincident => {
            p.circle_stroke(at, 4.5, stroke);
        }
        Constraint::Horizontal => {
            p.line_segment([at - vec2(6., 0.), at + vec2(6., 0.)], stroke);
        }
        Constraint::Vertical => {
            p.line_segment([at - vec2(0., 6.), at + vec2(0., 6.)], stroke);
        }
        _ => {
            let word = match kind {
                Constraint::Parallel => "∥",
                Constraint::Perpendicular => "⊥",
                Constraint::EqualLength | Constraint::EqualRadius => "=",
                Constraint::Tangent => "T",
                Constraint::Concentric => "◎",
                Constraint::Angle => "∠",
                Constraint::Radius => "R",
                Constraint::Diameter => "Ø",
                Constraint::Distance | Constraint::DistanceX | Constraint::DistanceY => "↔",
                _ => "•",
            };
            p.text(at, Align2::CENTER_CENTER, word, FontId::proportional(12.), color);
        }
    }
}

impl App {
    /// The bodies with their faces and edges, read again only when they change.
    fn design_shapes(&mut self, built: &Built) -> Shapes {
        let list: &[Body] = built.laid.as_deref().unwrap_or_default();
        // A rebuilt body has other faces and edges: what was picked on it is gone.
        if let Some(shapes) = &self.design.shapes
            && shapes.len() == list.len()
            && shapes.iter().zip(list).all(|(a, b)| a.0.vertices == b.vertices && a.0.triangles == b.triangles)
        {
            return shapes.clone();
        }
        self.design.solid = Default::default();
        self.design.hover = Default::default();
        let shapes: Shapes = Arc::new(built.shapes());
        self.design.shapes = Some(shapes.clone());
        shapes
    }

    /// Hover and click on the solids.
    fn pick_solid(&mut self, ui: &Ui, r: &Response, screen: &Screen, shapes: &[(Body, orca_cad::Topology)]) {
        let under = |p: Pos2| pick::resolve(shapes, &self.design.body_visible, screen.ray(p), p, |q| screen.at(q));
        self.design.hover = r.hover_pos().map(under).unwrap_or_default();
        // The right button offers for what is under it.
        let secondary = r.secondary_clicked();
        if !(r.clicked() || secondary) {
            return;
        }
        let Some(p) = r.interact_pointer_pos() else { return };
        let hit = under(p);
        if secondary && (hit == pick::Solid::None || hit.body() == self.design.solid.body()) {
            return;
        }
        let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
        let was = self.design.solid != pick::Solid::None;
        self.design.solid = self.design.solid.click(hit, add);
        self.design.view.stamp += 1;
        self.design.body_row = self.design.solid.body();
        if self.design.body_row.is_some() {
            self.design.row = None;
            self.design.failed = false;
            let text = self.picked_status(shapes);
            self.design.say(text);
        } else if was {
            let text = self.tr("Nothing selected");
            self.design.say(text);
        }
    }

    /// The line that says what got picked and what the next click does.
    fn picked_status(&self, shapes: &[(Body, orca_cad::Topology)]) -> String {
        let tagged = shapes.len() > 1;
        let line = |plain: &str, with: &str, body: usize| {
            if tagged { self.tr(with).replacen("%d", &(body + 1).to_string(), 1) } else { self.tr(plain) }
        };
        match &self.design.solid {
            pick::Solid::None => self.tr("Nothing selected"),
            pick::Solid::Body(b) => line(
                "Whole body selected — right-click for what applies to it",
                "Body %d selected (whole body) — right-click for what applies to it",
                *b,
            ),
            pick::Solid::Vertex(b, _) => line(
                "Vertex selected — click again for the whole body",
                "Body %d: vertex selected — click again for the whole body",
                *b,
            ),
            pick::Solid::Face(b, f) => line(
                "Face %d selected — right-click to push/pull it, or click again for the whole body",
                "Body %d: face %d selected — right-click to push/pull it, or click again for the whole body",
                *b,
            )
            .replace("%d", &f.to_string()),
            pick::Solid::Edge(b, set) if set.len() > 1 => {
                let (one, many) = (
                    "%zu edge selected — Shift+click adds or removes one, Fillet/Chamfer dresses them all",
                    "%zu edges selected — Shift+click adds or removes one, Fillet/Chamfer dresses them all",
                );
                let text = self.cat.plural(one, many, set.len() as u32).replace("%zu", &set.len().to_string());
                if tagged {
                    format!("{}: {text}", self.tr("Body %d").replace("%d", &(b + 1).to_string()))
                } else {
                    text
                }
            }
            pick::Solid::Edge(b, set) => line(
                "Edge %d selected — Shift+click to add edges, or click again for the whole body",
                "Body %d: edge %d selected — Shift+click to add edges, or click again for the whole body",
                *b,
            )
            .replace("%d", &set.last().copied().unwrap_or(0).to_string()),
        }
    }

    /// Starts a sketch on the picked face, when it is flat.
    pub(super) fn sketch_on_face(&mut self, d: &Document) -> bool {
        let pick::Solid::Face(b, f) = self.design.solid else {
            let text = self.tr("That face is not flat — click a flat face or a reference plane");
            self.design.say(text);
            return false;
        };
        let Some(plane) = self.design.shapes.as_ref().and_then(|s| s.get(b)?.1.plane(f)) else {
            let text = self.tr("That face is not flat — click a flat face or a reference plane");
            self.design.say(text);
            return false;
        };
        let name = format!("{} {}", self.tr("Sketch"), d.recipe.features.len() + 1);
        let mut on = self.tr("Picked face");
        if self.design.shapes.as_ref().is_some_and(|s| s.len() > 1) {
            on = self.tr("Picked face (Body %d)").replace("%d", &(b + 1).to_string());
        }
        self.design.open_sketch(Feature { name, plane, ..Default::default() }, None);
        self.design.session.face = Some(on.clone());
        let text = self.tr("Sketch plane: %s — pick a tool").replace("%s", &on);
        self.design.say(text);
        self.design.view.stamp += 1;
        true
    }

    /// The dark edges of the bodies, and the highlight of what is picked and hovered.
    fn solid_lines(&self, painter: &Painter, screen: &Screen, shapes: &[(Body, orca_cad::Topology)]) {
        let (a, b) = screen.ray(screen.rect.center());
        let toward = a - b;
        let dark = Color32::from_rgba_unmultiplied(20, 23, 28, 217);
        for (n, (body, topology)) in shapes.iter().enumerate() {
            if !self.design.body_visible.get(n).copied().unwrap_or(true) {
                continue;
            }
            // An edge shows while one of the faces that meet in it looks at the eye.
            let mut front = std::collections::HashSet::new();
            for (i, t) in body.triangles.iter().enumerate() {
                let [a, b, c] = t.map(|i| W::from(body.vertices[i as usize]).as_vec3());
                if (b - a).cross(c - a).dot(toward) > 0. {
                    front.insert(topology.face_of[i]);
                }
            }
            for edge in topology.edges.iter().filter(|e| e.faces.iter().any(|f| front.contains(f))) {
                // Cut away by the section view, an edge goes with its faces.
                for part in edge.points.split(|&p| self.design.section.is_some_and(|cut| !cut.keeps(p))) {
                    let points = part.iter().map(|&p| screen.at(W::from(p).as_vec3())).collect();
                    painter.add(Shape::line(points, Stroke::new(2., dark)));
                }
            }
        }
        // `quiet` is the promise under the pointer; the other one is the selection.
        let draw = |of: &pick::Solid, quiet: bool| {
            let Some((_, topology)) = of.body().and_then(|b| shapes.get(b)) else { return };
            let line = |n: usize, width: f32, color: Color32| {
                if let Some(e) = topology.edges.get(n) {
                    let points = e.points.iter().map(|&p| screen.at(W::from(p).as_vec3())).collect();
                    painter.add(Shape::line(points, Stroke::new(width, color)));
                }
            };
            let of_face = |f: usize| (0..topology.edges.len()).filter(move |&n| topology.edges[n].faces.contains(&f));
            let outline = |edges: &mut dyn Iterator<Item = usize>| {
                for n in edges {
                    if !quiet {
                        line(n, 4.5, Color32::from_rgb(13, 15, 20));
                    }
                    line(n, if quiet { 2. } else { 2.5 }, SELECTION);
                }
            };
            match of {
                pick::Solid::None => {}
                pick::Solid::Body(_) => outline(&mut (0..topology.edges.len())),
                pick::Solid::Face(_, f) => outline(&mut of_face(*f)),
                pick::Solid::Edge(_, set) => set.iter().for_each(|&n| line(n, 4., SELECTION)),
                pick::Solid::Vertex(_, p) => {
                    let at = screen.at(W::from(*p).as_vec3());
                    painter.rect_filled(Rect::from_center_size(at, Vec2::splat(9.)), 0., SELECTION);
                }
            }
        };
        if self.design.draft.is_none() {
            if self.design.hover != self.design.solid {
                draw(&self.design.hover, true);
            }
            draw(&self.design.solid, false);
        }
    }
}

/// The colour of what an editing tool would draw.
const GHOST: Color32 = Color32::from_rgb(77, 224, 168);

/// Where the number of the armed tool stands, and the count of an array.
fn op_labels(design: &Design, f: &Feature, screen: &Screen) -> Vec<(Rect, String, bool)> {
    let mode = design.session.mode;
    let op = &design.session.op;
    let Some((from, tip)) = op.handle(mode, f) else { return vec![] };
    let place = |p: glam::DVec2| screen.at(world(&f.plane, p.to_array()));
    let value = match mode {
        Mode::Rotate | Mode::PolarArray => format!("{:.1}°", op.shown(mode)),
        Mode::Scale => format!("{:.2}×", op.shown(mode)),
        _ => format!("{:.2} mm", op.shown(mode).abs()),
    };
    let size = |text: &str| vec2(9. * text.chars().count() as f32 + 8., 20.);
    let at = place(tip) + vec2(0., -22.);
    let mut out = vec![(Rect::from_center_size(at, size(&value)), value, false)];
    if matches!(mode, Mode::Array | Mode::PolarArray) {
        let text = format!("× {}", op.count);
        out.push((Rect::from_center_size(place(from) + vec2(0., 24.), size(&text)), text, true));
    }
    out
}

impl App {
    /// The pointer while an editing tool is armed.
    fn op_pointer(
        &mut self,
        ui: &Ui,
        r: &Response,
        screen: &Screen,
        plane: &SketchPlane,
        at: [f64; 2],
        tolerance: f64,
    ) {
        let mode = self.design.session.mode;
        let Some(f) = self.design.draft.clone() else { return };
        if r.drag_started_by(PointerButton::Primary)
            && let Some(from) = ui.input(|i| i.pointer.press_origin()).and_then(|p| screen.on(plane, p))
            && let Some((_, tip)) = self.design.session.op.handle(mode, &f)
        {
            self.design.session.pulling = tip.distance(from.into()) <= 2.5 * tolerance;
        }
        if self.design.session.pulling {
            self.design.session.op.drag(mode, &f, at.into());
            if r.drag_stopped() {
                self.design.session.pulling = false;
            }
            return;
        }
        if !r.clicked() {
            return;
        }
        let label = r
            .interact_pointer_pos()
            .and_then(|p| op_labels(&self.design, &f, screen).into_iter().find(|l| l.0.contains(p)));
        if let Some((_, _, count)) = label {
            self.design.edit_op(count);
            return;
        }
        let hit = inference::snap(&f.entities, at, tolerance, false).and_then(|s| s.entity);
        self.design.failed = false;
        let result = self.design.op_click(at, hit, tolerance);
        self.design_report(result);
    }

    /// The preview, the arrow and the numbers of the armed tool.
    fn op_overlay(&self, painter: &Painter, screen: &Screen, f: &Feature) {
        let mode = self.design.session.mode;
        let entities = self.design.session.op.ghost(mode, f);
        if !entities.is_empty() {
            let ghost = Feature { entities, ..Default::default() };
            screen.draw(painter, &f.plane, &ghost, Stroke::new(1.5, GHOST.gamma_multiply(0.7)), None);
        }
        let Some((from, tip)) = self.design.session.op.handle(mode, f) else { return };
        let [from, tip] = [from, tip].map(|p| screen.at(world(&f.plane, p.to_array())));
        painter.arrow(from, tip - from, Stroke::new(1.5, GHOST));
        painter.circle_filled(tip, 4., GHOST);
        for (rect, text, _) in op_labels(&self.design, f, screen) {
            painter.rect_filled(rect, 2., Color32::from_black_alpha(150));
            painter.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(look::TEXT), GHOST);
        }
    }
}
