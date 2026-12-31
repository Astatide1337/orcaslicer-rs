//! UVEditorCanvas. Coordinates run down the screen, matching the height map.
use eframe::egui::*;
use orca_edit::uv::{Edits, Layout};
use orca_mesh::IndexedTriangleSet;
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(PartialEq, Eq, Clone, Copy)]
enum Mode {
    Island,
    Vertex,
    Edge,
}
pub(super) struct Canvas {
    pub open: bool,
    pub paint: orca_model::FacetsAnnotation,
    pub mesh: Arc<IndexedTriangleSet>,
    pub layout: Layout,
    pub edits: Edits,
    selected: BTreeSet<usize>,
    mode: Mode,
    pan: Vec2,
    zoom: f32,
    fit: bool,
    undo: Vec<Edits>,
    redo: Vec<Edits>,
    snap: bool,
    checker: bool,
}
fn inside(p: Pos2, t: [Pos2; 3]) -> bool {
    let d = [0, 1, 2].map(|i| {
        let a = t[(i + 1) % 3] - t[i];
        let b = p - t[i];
        a.x * b.y - a.y * b.x
    });
    !(d.iter().any(|&x| x < 0.) && d.iter().any(|&x| x > 0.))
}
fn near(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let v = b - a;
    let t = ((p - a).dot(v) / v.length_sq().max(1e-12)).clamp(0., 1.);
    p.distance_sq(a + v * t)
}
impl Canvas {
    pub fn new(volume: &orca_model::ModelVolume, slot: usize, angle: f32) -> Result<Self, String> {
        let mesh = volume.mesh.clone();
        let paint = volume.texture_displacement_facets[slot].clone();
        let mut m = (*mesh).clone();
        m.compactify_vertices();
        let (patch, _) = orca_model::TriangleSelector::new(&m, &paint).get_facets_strict(1);
        let layout = Layout::planar(&patch, angle, 0.)?;
        let edits = Edits::new(&layout);
        Ok(Self {
            open: true,
            paint,
            mesh,
            layout,
            edits,
            mode: Mode::Island,
            pan: Vec2::ZERO,
            zoom: 1.,
            fit: true,
            selected: BTreeSet::new(),
            undo: vec![],
            redo: vec![],
            snap: false,
            checker: true,
        })
    }
    fn record(&mut self) {
        if self.undo.len() >= 32 {
            self.undo.remove(0);
        }
        self.undo.push(self.edits.clone());
        self.redo.clear();
    }
    fn pick(&self, p: Pos2, points: &[Pos2]) -> Option<usize> {
        let best = |v: Vec<(usize, f32)>| {
            v.into_iter().filter(|v| v.1 < 28. * 28.).min_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0)
        };
        match self.mode {
            Mode::Vertex => best(points.iter().enumerate().map(|(i, x)| (i, x.distance_sq(p))).collect()),
            Mode::Edge => best(
                self.layout
                    .boundary
                    .iter()
                    .enumerate()
                    .map(|(i, &[a, b])| (i, near(p, points[a], points[b])))
                    .collect(),
            ),
            Mode::Island => {
                let mut hit = None;
                for &f in &self.layout.triangles {
                    if inside(p, f.map(|v| points[v])) {
                        let c = self.layout.chart[f[0]];
                        if self.selected.contains(&c) {
                            return Some(c);
                        }
                        hit = Some(c)
                    }
                }
                hit
            }
        }
    }
    fn translate(&mut self, d: Vec2) {
        if self.mode == Mode::Island {
            for &c in &self.selected {
                let t = &mut self.edits.transforms[c];
                t.offset = (Vec2::from(t.offset) + d).into();
            }
            return;
        }
        let ids = if self.mode == Mode::Edge {
            self.selected.iter().flat_map(|&i| self.layout.boundary[i]).collect()
        } else {
            self.selected.clone()
        };
        for i in ids {
            let m = self.edits.transforms[self.layout.chart[i]].matrix([0.; 2]);
            let (c, s) = (m[0][0], m[1][0]);
            let den = c * c + s * s;
            if den > 1e-12 {
                let v = self.edits.overrides.entry(i).or_insert(self.layout.uvs[i]);
                v[0] += (c * d.x + s * d.y) / den;
                v[1] += (c * d.y - s * d.x) / den;
            }
        }
    }
    pub fn show(&mut self, ctx: &Context, tile: f32, rotation: f32, offset: [f32; 2], tiled: bool) {
        let mut open = self.open;
        Window::new("UV Editor").open(&mut open).default_size([580., 480.]).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (mode, label) in [(Mode::Island, "Island"), (Mode::Vertex, "Vertex"), (Mode::Edge, "Edge")] {
                    if ui.selectable_value(&mut self.mode, mode, label).changed() {
                        self.selected.clear()
                    }
                }
                if ui.button("Fit").clicked() {
                    self.fit = true
                }
                crate::controls::tick(ui, &mut self.snap, "Snap");
                crate::controls::tick(ui, &mut self.checker, "Checker");
                if ui.button("Undo").clicked()
                    && let Some(e) = self.undo.pop()
                {
                    self.redo.push(std::mem::replace(&mut self.edits, e));
                }
                if ui.button("Redo").clicked()
                    && let Some(e) = self.redo.pop()
                {
                    self.undo.push(std::mem::replace(&mut self.edits, e));
                }
                if ui.button("Reset").clicked() {
                    self.record();
                    self.edits = Edits::new(&self.layout);
                    self.fit = true
                }
            });
            if self.mode == Mode::Island {
                ui.horizontal_wrapped(|ui| {
                    for (label, deg, scale) in
                        [("↶ 90°", -90., 1.), ("↷ 90°", 90., 1.), ("−10%", 0., 0.9), ("+10%", 0., 1.1)]
                    {
                        if ui.add_enabled(!self.selected.is_empty(), Button::new(label)).clicked() {
                            self.record();
                            for &i in &self.selected {
                                let x = &mut self.edits.transforms[i];
                                x.rotation += deg;
                                x.scale = (x.scale * scale).clamp(0.001, 1000.);
                            }
                        }
                    }
                });
            }
            let (resp, painter) =
                ui.allocate_painter(ui.available_size().max(vec2(160., 160.)), Sense::click_and_drag());
            let r = resp.rect;
            let aspect = r.width() / r.height();
            let side = r.width().min(r.height());
            let (s, c) = (rotation * std::f32::consts::PI / 180.).sin_cos();
            let to_uv = |[x, y]: [f32; 2]| vec2((x * c - y * s) / tile + offset[0], (x * s + y * c) / tile + offset[1]);
            let raw: Vec<_> = (0..self.layout.uvs.len()).map(|i| to_uv(self.edits.uv(&self.layout, i))).collect();
            if self.fit {
                let (mut lo, mut hi) =
                    raw.iter().fold((Vec2::ZERO, Vec2::splat(1.)), |(a, b), &p| (a.min(p), b.max(p)));
                if tiled {
                    lo = lo.floor();
                    hi = hi.ceil()
                }
                self.pan = (lo + hi) * 0.5;
                let half = (hi - lo) * 0.5;
                self.zoom = (1.1 * (half.x / aspect.max(1.)).max(half.y * aspect.min(1.))).max(0.05);
                self.fit = false;
            }
            if resp.hovered()
                && let Some(p) = resp.hover_pos()
            {
                let old = self.zoom;
                self.zoom = (old * (-ui.input(|i| i.smooth_scroll_delta.y) * 0.002).exp()).clamp(0.001, 1e6);
                self.pan += (p - r.center()) * (2. * (old - self.zoom) / side);
            }
            let unit = side / (2. * self.zoom);
            let screen = |v: Vec2| r.center() + (v - self.pan) * unit;
            let points: Vec<_> = raw.iter().copied().map(screen).collect();
            painter.rect_filled(r, 0., Color32::from_gray(37));
            if self.checker {
                for i in 0..16 {
                    for j in 0..16 {
                        let p = screen(vec2(i as f32 / 16., j as f32 / 16.));
                        painter.rect_filled(
                            Rect::from_min_size(p, Vec2::splat(unit / 16.)),
                            0.,
                            Color32::from_gray(if (i + j) % 2 == 0 { 76 } else { 106 }),
                        );
                    }
                }
            }
            for &f in &self.layout.triangles {
                let selected = self.mode == Mode::Island && self.selected.contains(&self.layout.chart[f[0]]);
                painter.add(Shape::convex_polygon(
                    f.map(|i| points[i]).to_vec(),
                    if selected {
                        Color32::from_rgba_unmultiplied(255, 166, 32, 110)
                    } else {
                        Color32::from_rgba_unmultiplied(48, 200, 124, 65)
                    },
                    Stroke::new(0.5, Color32::DARK_GREEN),
                ));
            }
            for (i, &[a, b]) in self.layout.boundary.iter().enumerate() {
                painter.line_segment(
                    [points[a], points[b]],
                    if self.mode == Mode::Edge && self.selected.contains(&i) {
                        Stroke::new(3., Color32::YELLOW)
                    } else {
                        Stroke::new(1., Color32::LIGHT_GREEN)
                    },
                );
            }
            if self.mode == Mode::Vertex {
                for (i, &p) in points.iter().enumerate() {
                    painter.circle_filled(
                        p,
                        3.,
                        if self.selected.contains(&i) { Color32::YELLOW } else { Color32::WHITE },
                    );
                }
            }
            if (resp.clicked() || resp.drag_started_by(PointerButton::Primary))
                && let Some(pos) = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos())
            {
                let hit = self.pick(pos, &points);
                let ctrl = ui.input(|i| i.modifiers.command);
                if !ctrl && hit.is_none_or(|h| !self.selected.contains(&h)) {
                    self.selected.clear()
                }
                if let Some(i) = hit {
                    if ctrl && self.selected.contains(&i) {
                        self.selected.remove(&i);
                    } else {
                        self.selected.insert(i);
                    }
                }
                if resp.drag_started() && !self.selected.is_empty() {
                    self.record()
                }
            }
            let inverse = |d: Vec2| vec2(d.x * c + d.y * s, -d.x * s + d.y * c) * tile;
            if resp.dragged() {
                let delta = resp.drag_delta() / unit;
                if !resp.dragged_by(PointerButton::Primary) || self.selected.is_empty() {
                    self.pan -= delta
                } else {
                    self.translate(inverse(delta))
                }
                ctx.request_repaint();
            }
            if resp.drag_stopped_by(PointerButton::Primary)
                && self.snap
                && self.mode == Mode::Island
                && self.selected.len() == 1
            {
                let mut best = 28. * 28.;
                let mut shift = Vec2::ZERO;
                let mut grid = std::collections::HashMap::<(i32, i32), Vec<Pos2>>::new();
                let cell = |p: Pos2| ((p.x / 28.).floor() as i32, (p.y / 28.).floor() as i32);
                for &[j, _] in &self.layout.boundary {
                    if !self.selected.contains(&self.layout.chart[j]) {
                        grid.entry(cell(points[j])).or_default().push(points[j]);
                    }
                }
                for &[i, _] in &self.layout.boundary {
                    if self.selected.contains(&self.layout.chart[i]) {
                        let (x, y) = cell(points[i]);
                        for dx in -1..=1 {
                            for dy in -1..=1 {
                                if let Some(bucket) = grid.get(&(x.saturating_add(dx), y.saturating_add(dy))) {
                                    for &q in bucket {
                                        let d = q - points[i];
                                        if d.length_sq() < best {
                                            best = d.length_sq();
                                            shift = d
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                self.translate(inverse(shift / unit));
            }
        });
        self.open = open;
    }
}

#[test]
fn edit_cube_and_bake() -> Result<(), String> {
    use crate::scene::Editor;
    let mut editor = Editor::default();
    editor.load(std::path::Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"))?;
    let v = &mut editor.scene.model.objects[0].volumes[0];
    for i in 0..v.mesh.indices().len() {
        assert!(v.texture_displacement_facets[0].set_triangle_from_string(i, "4"))
    }
    let mut canvas = Canvas::new(v, 0, 30.)?;
    assert_eq!(canvas.layout.centers.len(), 6);
    let ctx = Context::default();
    let frame = ctx.run(RawInput::default(), |ctx| canvas.show(ctx, 40., 0., [0.; 2], true));
    assert!(!frame.shapes.is_empty());
    let mut image = resvg::tiny_skia::Pixmap::new(2, 2).unwrap();
    image.data_mut().copy_from_slice(&[0, 0, 0, 255, 255, 255, 255, 255, 0, 0, 0, 255, 255, 255, 255, 255]);
    let png = image.encode_png().unwrap();
    let mut settings = super::Texture {
        png: png.into(),
        depth: 0.5,
        unwrap: true,
        scale: 40.,
        uv: Some(canvas),
        ..Default::default()
    };
    let mut initial = editor.scene.clone();
    super::texture(&mut initial, std::slice::from_ref(&settings), Default::default())?;
    let canvas = settings.uv.as_mut().unwrap();
    canvas.selected.insert(0);
    canvas.translate(vec2(10., 0.));
    canvas.mode = Mode::Edge;
    canvas.translate(vec2(0., 1.));
    assert_eq!(canvas.edits.overrides.len(), 2);
    canvas.mode = Mode::Vertex;
    canvas.translate(vec2(1., 0.));
    super::texture(&mut editor.scene, std::slice::from_ref(&settings), Default::default())?;
    assert_ne!(
        editor.scene.model.objects[0].volumes[0].mesh.vertices(),
        initial.model.objects[0].volumes[0].mesh.vertices()
    );
    Ok(())
}
