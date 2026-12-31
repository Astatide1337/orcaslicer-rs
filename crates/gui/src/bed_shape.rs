//! `BedShapeDialog.cpp` and `2DBed.cpp`: the size, origin and artwork of the plate.
use super::*;
use crate::look::Look;
use orca_config::Value;
use orca_geometry::Scale;
use orca_plates::{BuildVolume, BuildVolumeType};
use orca_presets::Kind;

type Shape2 = Vec<[f64; 2]>;
#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Rectangle,
    Circle,
    Custom,
}
const PAGES: [(Page, &str); 3] =
    [(Page::Rectangle, "Rectangular"), (Page::Circle, "Circular"), (Page::Custom, "Custom")];

pub struct Dialog {
    page: Page,
    size: [f64; 2],
    origin: [f64; 2],
    diameter: f64,
    loaded: Shape2,
    shape: Shape2,
    texture: String,
    model: String,
    error: String,
}

fn rectangle([x, y]: [f64; 2], [dx, dy]: [f64; 2]) -> Shape2 {
    let ([x0, x1], [y0, y1]) = ([0. - dx, x - dx], [0. - dy, y - dy]);
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}
fn circle(diameter: f64) -> Shape2 {
    let r = diameter / 2.;
    // The build volume recognizes a circle by this number of edges.
    let angle = |i: i32| f64::from(i) * (2. * std::f64::consts::PI) / 72.;
    (1..=72).map(|i| [r * angle(i).cos(), r * angle(i).sin()]).collect()
}
/// The outline of a model on the plate.
fn projection(path: &Path) -> Result<Shape2, &'static str> {
    let mesh = orca_project::read_stl(path, 80).map_err(|_| "Error: invalid model")?;
    let scale = Scale::Standard;
    let mut areas = mesh.horizontal_projection(scale);
    match areas.len() {
        0 => return Err("The selected file contains no geometry."),
        1 => {}
        _ => return Err("The selected file contains several disjointed areas. This is not supported."),
    }
    let mut outline = areas.remove(0).contour;
    if outline.area() < 0. {
        outline.points.reverse();
    }
    Ok(outline.points.iter().map(|p| [scale.unscaled(p.x), scale.unscaled(p.y)]).collect())
}
/// Where a line at `value` on `axis` lies inside the shape.
fn inside(shape: &Shape2, axis: usize, value: f64) -> Vec<[f64; 2]> {
    let next = shape.iter().cycle().skip(1);
    let mut at: Vec<f64> = shape
        .iter()
        .zip(next)
        .filter(|(a, b)| (a[axis] <= value) != (b[axis] <= value))
        .map(|(a, b)| a[1 - axis] + (value - a[axis]) / (b[axis] - a[axis]) * (b[1 - axis] - a[1 - axis]))
        .collect();
    at.sort_by(f64::total_cmp);
    at.chunks_exact(2).map(|c| [c[0], c[1]]).collect()
}
fn grid_step(shape: &Shape2) -> i32 {
    let span = |i: usize| {
        let values = || shape.iter().map(|p| p[i]);
        values().fold(f64::NEG_INFINITY, f64::max) - values().fold(f64::INFINITY, f64::min)
    };
    match span(0).min(span(1)) as i32 {
        6000.. => 100,
        1200.. => 50,
        600.. => 20,
        _ => 10,
    }
}

impl Dialog {
    pub fn new(c: &orca_config::DynamicConfig) -> Self {
        let mut shape = c.points("printable_area").to_vec();
        let area: f64 = shape.iter().zip(shape.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum();
        if area < 0. {
            shape.reverse();
        }
        let volume = BuildVolume::new(&shape, 0., &[], &[], Scale::Standard);
        let page = match volume.kind {
            BuildVolumeType::Circle => Page::Circle,
            BuildVolumeType::Convex | BuildVolumeType::Custom => Page::Custom,
            _ => Page::Rectangle,
        };
        let mut d = Self {
            page,
            size: [200.; 2],
            origin: [0.; 2],
            diameter: 200.,
            loaded: vec![],
            shape: shape.clone(),
            texture: c.string("bed_custom_texture").unwrap_or_default().into(),
            model: c.string("bed_custom_model").unwrap_or_default().into(),
            error: String::new(),
        };
        match page {
            Page::Circle => d.diameter = 2. * volume.circle.map_or(0., |c| c.radius) / Scale::Standard.scale(1.),
            Page::Custom => d.loaded = shape,
            Page::Rectangle if !shape.is_empty() => {
                let b = volume.bbox;
                d.size = [b.max[0] - b.min[0], b.max[1] - b.min[1]];
                d.origin = [0. - b.min[0], 0. - b.min[1]];
            }
            Page::Rectangle => {}
        }
        d.update();
        d
    }
    /// The shape of the visible page. Nothing changes while a size is zero.
    fn update(&mut self) {
        match self.page {
            Page::Rectangle if self.size.contains(&0.) => {}
            Page::Rectangle => self.shape = rectangle(self.size, self.origin),
            Page::Circle if self.diameter == 0. => {}
            Page::Circle => self.shape = circle(self.diameter),
            Page::Custom => self.shape = self.loaded.clone(),
        }
    }
    /// `Bed_2D`, which fills `area`.
    fn draw(&self, ui: &Ui, area: Rect, grid: &str) {
        let dark = ui.visuals().dark_mode;
        let paint = ui.painter();
        if self.shape.is_empty() {
            return;
        }
        let mut b = Rect::from_min_max(Pos2::ZERO, Pos2::ZERO);
        for p in &self.shape {
            b.extend_with(pos2(p[0] as f32, p[1] as f32));
        }
        let room = area;
        let scale = (room.width() / b.width()).min(room.height() / b.height());
        let pixel = |x: f64, y: f64| {
            let v = (pos2(x as f32, y as f32) - b.center()) * scale;
            room.center() + vec2(v.x, -v.y)
        };
        let rgb = |c: [f32; 3], k: f32| {
            let [r, g, b] = c.map(|v| (v * k * 255.) as u8);
            Color32::from_rgb(r, g, b)
        };
        let fill = rgb(if dark { [0.255, 0.255, 0.283] } else { [0.3255, 0.337, 0.337] }, 0.8);
        let bold = Color32::from_gray(if dark { 120 } else { 175 });
        for row in room.top() as i32..=room.bottom() as i32 {
            let y = f64::from(b.center().y - (row as f32 + 0.5 - room.center().y) / scale);
            for [from, to] in inside(&self.shape, 1, y) {
                let x = Rangef::new(pixel(from, y).x, pixel(to, y).x);
                paint.rect_filled(Rect::from_x_y_ranges(x, Rangef::new(row as f32, row as f32 + 1.)), 0., fill);
            }
        }
        let step = grid_step(&self.shape);
        for axis in 0..2 {
            let low = self.shape.iter().map(|p| p[axis]).fold(f64::INFINITY, f64::min);
            let high = self.shape.iter().map(|p| p[axis]).fold(f64::NEG_INFINITY, f64::max);
            let from = (low / f64::from(step)).ceil() as i32;
            for n in from..=(high / f64::from(step)).floor() as i32 {
                let at = f64::from(n * step);
                let color = if n % 5 == 0 { bold } else { bold.gamma_multiply(0.6) };
                for [a, b] in inside(&self.shape, axis, at) {
                    let line = if axis == 0 { [pixel(at, a), pixel(at, b)] } else { [pixel(a, at), pixel(b, at)] };
                    paint.line_segment(line, Stroke::new(1., color));
                }
            }
        }
        let outline = self.shape.iter().map(|p| pixel(p[0], p[1])).collect();
        paint.add(Shape::closed_line(outline, Stroke::new(1., bold)));
        let zero = pixel(0., 0.);
        paint.line_segment([zero, zero + vec2(50., 0.)], Stroke::new(2., Color32::from_rgb(192, 0, 0)));
        paint.line_segment([zero, zero - vec2(0., 50.)], Stroke::new(2., Color32::from_rgb(0, 192, 0)));
        paint.circle_filled(zero, 3., Color32::from_rgb(0, 0, 192));
        let font = FontId::proportional(look::TEXT);
        let text = paint.layout_no_wrap("(0,0)".into(), font.clone(), Color32::WHITE);
        let place = zero + vec2(3., -text.size().y - 3.);
        paint.rect_filled(Rect::from_min_size(place, text.size()), 0., fill);
        paint.galley(place, text, Color32::WHITE);
        let corner = pixel(b.min.x.into(), b.min.y.into()) + vec2(0., 6.);
        let label = grid.replacen("%d", &step.to_string(), 1);
        paint.text(corner, Align2::LEFT_TOP, label, font, ui.visuals().text_color());
    }
}

/// A `wxStaticBoxSizer`: a frame whose top edge runs through its title.
fn group(ui: &Ui, frame: Rect, title: &str) {
    let look = Look::of(ui);
    ui.painter().rect_stroke(frame, 0., Stroke::new(1., look.line), StrokeKind::Inside);
    let text = ui.painter().layout_no_wrap(title.into(), FontId::proportional(look::TEXT), look.text);
    let at = frame.left_top() - vec2(0., text.size().y / 2.);
    ui.painter().rect_filled(Rect::from_min_size(at, text.size() + vec2(4., 0.)), 0., look.panel);
    ui.painter().galley(at, text, look.text);
}
/// An expanded button at its own place.
fn wide(ui: &mut Ui, place: Rect, enabled: bool, text: &str) -> Response {
    let mut child = ui.new_child(UiBuilder::new().max_rect(place));
    crate::controls::button(&mut child, enabled, false, text, place.size())
}
/// A field of `BedShapeDialog` with its axis before and its unit behind the number.
/// A number counts when the field is left.
fn number(
    ui: &mut Ui,
    place: Rect,
    id: Id,
    (axis, unit): (&str, &str),
    value: &mut f64,
    range: std::ops::RangeInclusive<f64>,
) -> bool {
    let look = Look::of(ui);
    let active = ui.memory(|m| m.has_focus(id)) || ui.rect_contains_pointer(place);
    let line = if active { look::TEAL } else { look.line };
    ui.painter().rect_stroke(place, 0., Stroke::new(1., line), StrokeKind::Inside);
    let font = FontId::proportional(12.);
    let middle = place.left_center() + vec2(8., 0.);
    ui.painter().text(middle, Align2::LEFT_CENTER, axis, font.clone(), look.soft);
    let corner = place.right_bottom() - vec2(9., 5.);
    let unit = ui.painter().text(corner, Align2::RIGHT_BOTTOM, unit, font, look.soft);
    let entry = Rect::from_min_max(place.min + vec2(21., 0.), pos2(unit.left() - 2., place.max.y));
    let mut text = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| value.to_string());
    let input = TextEdit::singleline(&mut text).id(id).frame(false).font(FontId::proportional(look::TEXT));
    let response = ui.put(entry, input.vertical_align(Align::Center).margin(Margin::ZERO));
    if response.changed() {
        ui.data_mut(|d| d.insert_temp(id, text.clone()));
    }
    if !response.lost_focus() {
        return false;
    }
    let typed = ui.data_mut(|d| d.remove_temp::<String>(id));
    let Some(typed) = typed.filter(|_| !ui.input(|i| i.key_pressed(Key::Escape))) else { return false };
    let Ok(typed) = typed.trim().replace(',', ".").parse::<f64>() else { return false };
    let typed = typed.clamp(*range.start(), *range.end());
    let changed = typed != *value;
    *value = typed;
    changed
}

impl App {
    fn choose_file(&mut self, d: &mut Dialog, title: &str, extensions: &[&str]) -> Option<PathBuf> {
        let (kind, filter) = match extensions {
            ["stl"] => ("STL files", "*.stl *.STL"),
            _ => ("Texture", "*.png *.svg *.PNG *.SVG"),
        };
        match dialog::Chooser::new(self.tr(title)).kind(self.tr(kind)).pick(filter) {
            Ok(path) => {
                let path = path?;
                let ext = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
                if extensions.contains(&&*ext) {
                    return Some(path);
                }
                d.error = self.tr("Invalid file format.");
            }
            Err(e) => d.error = e,
        }
        None
    }
    /// The box with the file name of a texture or model and the buttons to load or remove it.
    fn bed_file(&self, ui: &mut Ui, at: Pos2, title: &str, path: &str) -> (bool, bool) {
        let place = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(at + vec2(x, y), vec2(w, h));
        group(ui, place(0., 0., 373., 142.), &self.tr(title));
        let name = Path::new(path).file_name().map_or(self.tr("None"), |n| n.to_string_lossy().into_owned());
        let missing = !path.is_empty() && !Path::new(path).exists();
        let color = if missing { ui.visuals().error_fg_color } else { Look::of(ui).text };
        let label = ui.put(place(16., 24., 342., 20.), |ui: &mut Ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(name).color(color)).truncate())
            })
            .inner
        });
        if !path.is_empty() {
            label.tip(if missing { format!("{} {path}", self.tr("Not found:")) } else { path.into() });
        }
        let load = wide(ui, place(16., 59., 342., 34.), true, &self.tr("Load...")).clicked();
        let remove = wide(ui, place(16., 95., 342., 32.), !path.is_empty(), &self.tr("Remove")).clicked();
        (load, remove)
    }
    pub fn bed_shape(&mut self, ctx: &Context) {
        let Some(mut d) = self.settings.bed.take() else { return };
        let mut answer = None;
        let modal = Modal::new(Id::new("bed shape")).margin(10).show(ctx, |ui| {
            crate::controls::title(ui, self.tr("Bed Shape"));
            ui.spacing_mut().item_spacing.y = 0.;
            let (all, _) = ui.allocate_exact_size(vec2(768., 466.), Sense::hover());
            let place = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(all.min + vec2(x, y), vec2(w, h));
            group(ui, place(0., 9., 373., 43.), &self.tr("Shape"));
            let before = d.page;
            let name = PAGES.iter().find(|p| p.0 == d.page).unwrap().1;
            ui.scope_builder(UiBuilder::new().max_rect(place(4., 22., 365., 27.)), |ui| {
                ComboBox::from_id_salt("shape").width(365.).selected_text(self.tr(name)).show_ui(ui, |ui| {
                    for (page, name) in PAGES {
                        crate::controls::row_value(ui, &mut d.page, page, self.tr(name));
                    }
                });
            });
            let mut changed = d.page != before;
            group(ui, place(0., 60., 373., 91.), &self.tr("Settings"));
            let mut row = |ui: &mut Ui, y: f32, label: &str, tip: &str, values: &mut [f64], low: f64| {
                let text = format!("{}:", self.tr(label));
                let at = place(7., y, 120., 26.);
                let font = FontId::proportional(look::TEXT);
                let shown = ui.painter().text(at.left_center(), Align2::LEFT_CENTER, text, font, Look::of(ui).text);
                ui.interact(shown, ui.id().with(label), Sense::hover()).tip(self.tr(tip));
                let two = values.len() == 2;
                for (i, v) in values.iter_mut().enumerate() {
                    let at = place(127. + 120. * i as f32, y, if two { 119. } else { 239. }, 26.);
                    let axis = if two { ["X", "Y"][i] } else { "" };
                    let id = ui.id().with((label, i));
                    changed |= number(ui, at, id, (axis, &self.tr("mm")), v, low..=214700.);
                }
            };
            match d.page {
                Page::Rectangle => {
                    let tip = "Size in X and Y of the rectangular plate.";
                    row(ui, 76., "Size", tip, &mut d.size, 0.);
                    let tip = "Distance of the 0,0 G-code coordinate from the front left corner of the rectangle.";
                    row(ui, 104., "Origin", tip, &mut d.origin, -107350.);
                }
                Page::Circle => {
                    let tip = "Diameter of the print bed. It is assumed that origin (0,0) is located in the center.";
                    row(ui, 76., "Diameter", tip, std::slice::from_mut(&mut d.diameter), 0.);
                }
                Page::Custom => {
                    let button = place(16., 76., 342., 34.);
                    if wide(ui, button, true, &self.tr("Load shape from STL...")).clicked()
                        && let Some(path) =
                            self.choose_file(&mut d, "Choose an STL file to import bed shape from:", &["stl"])
                    {
                        match projection(&path) {
                            Ok(shape) => (d.loaded, changed) = (shape, true),
                            Err(e) => d.error = self.tr(e),
                        }
                    }
                }
            }
            if changed {
                d.error.clear();
                d.update();
            }
            let (load, remove) = self.bed_file(ui, all.min + vec2(0., 161.), "Texture", &d.texture);
            if load
                && let Some(path) =
                    self.choose_file(&mut d, "Choose a file to import bed texture from (PNG/SVG):", &["png", "svg"])
            {
                d.texture = path.to_string_lossy().into_owned();
            }
            if remove {
                d.texture.clear();
            }
            let (load, remove) = self.bed_file(ui, all.min + vec2(0., 313.), "Model", &d.model);
            if load
                && let Some(path) = self.choose_file(&mut d, "Choose an STL file to import bed model from:", &["stl"])
            {
                d.model = path.to_string_lossy().into_owned();
            }
            if remove {
                d.model.clear();
            }
            d.draw(ui, place(394., 46., 365., 364.), &self.tr("1x1 Grid: %d mm"));
            // The controls put above took the cursor back.
            ui.advance_cursor_after_rect(all);
            if !d.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &d.error);
            }
            crate::controls::answers(ui, |ui| {
                for (label, yes) in [("OK", true), ("Cancel", false)] {
                    let r = if yes {
                        crate::controls::main(ui, true, self.tr(label))
                    } else {
                        crate::controls::other(ui, true, self.tr(label))
                    };
                    if r.clicked() {
                        answer = Some(yes);
                    }
                }
            });
        });
        match answer.or(modal.should_close().then_some(false)) {
            Some(true) if !d.shape.is_empty() => {
                if let Err(e) = self.set_bed(d) {
                    self.message = e;
                }
            }
            Some(_) => {}
            None => self.settings.bed = Some(d),
        }
    }
    fn set_bed(&mut self, d: Dialog) -> Result<(), String> {
        let before = self.editor.scene.config.clone();
        let mut c = before.clone();
        let values = [
            ("printable_area", Value::Points(d.shape)),
            ("bed_custom_texture", Value::String(d.texture)),
            ("bed_custom_model", Value::String(d.model)),
        ];
        for (key, value) in values {
            c.set(key, value).map_err(|e| e.to_string())?;
        }
        if before.diff(&c).is_empty() {
            return Ok(());
        }
        let artwork = self.settings.bundle.as_ref().and_then(|b| settings::artwork(&self.root, b, &c));
        self.editor.configure_fields(|s| {
            s.config = c;
            s.artwork = artwork;
            s.refresh_bed()
        })?;
        self.view = None;
        self.fit = Some(camera::Fit::Bed);
        self.sync_edits(&before, Kind::Machine).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returning_to_saved_bed_preserves_instance_positions() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path());
        assert!(app.desktop.start(dir.path(), &[]).unwrap());
        app.load(std::path::Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj"));
        app.editor.scene.default_towers(0, true).unwrap();
        let original = Dialog::new(&app.editor.scene.config);
        let mut changed = Dialog::new(&app.editor.scene.config);
        changed.shape = rectangle([300., 290.], [0., 0.]);
        let before = app.editor.scene.model.objects[0].instances[0].transform;
        app.write_file("save_project_as", &dir.path().join("bed.3mf")).unwrap();
        app.set_bed(changed).unwrap();
        assert!(app.dirty());
        app.set_bed(original).unwrap();
        assert_eq!(app.editor.scene.model.objects[0].instances[0].transform, before);
        assert!(!app.dirty());
    }
    #[test]
    fn shapes_are_recognized_again() {
        let mut c = scene::Scene::default().config;
        for (page, shape) in [
            (Page::Rectangle, rectangle([220., 250.], [10., 0.])),
            (Page::Circle, circle(180.)),
            (Page::Custom, vec![[0., 0.], [100., 0.], [120., 50.], [100., 100.], [0., 100.]]),
        ] {
            c.set("printable_area", Value::Points(shape.clone())).unwrap();
            let d = Dialog::new(&c);
            assert_eq!(d.page, page);
            for (a, b) in d.shape.iter().zip(&shape) {
                assert!((a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5, "{a:?} {b:?}");
            }
        }
        let mut s = scene::Scene::default();
        s.config.set("printable_area", Value::Points(circle(180.))).unwrap();
        s.refresh_bed().unwrap();
        assert!(s.center().iter().all(|v| v.abs() < 1e-9), "{:?}", s.center());
        c.set("printable_area", Value::Points(rectangle([220., 250.], [10., 0.]))).unwrap();
        let d = Dialog::new(&c);
        assert_eq!((d.size, d.origin), ([220., 250.], [10., 0.]));
    }
    #[test]
    fn a_typed_size_counts_when_the_field_is_left() {
        let ctx = Context::default();
        let id = Id::new("size");
        let mut value = 220.;
        let mut frame = |events: Vec<Event>, focus: Option<bool>| {
            let mut changed = false;
            let _ = ctx.run(RawInput { events, ..Default::default() }, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    match focus {
                        Some(true) => ui.memory_mut(|m| m.request_focus(id)),
                        Some(false) => ui.memory_mut(|m| m.surrender_focus(id)),
                        None => {}
                    }
                    let place = Rect::from_min_size(pos2(10., 10.), vec2(120., 26.));
                    changed = number(ui, place, id, ("X", "mm"), &mut value, 0. ..=1000.);
                });
            });
            (changed, value)
        };
        frame(vec![], Some(true));
        let all =
            Event::Key { key: Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND };
        assert_eq!(frame(vec![all, Event::Text("2500".into())], None), (false, 220.));
        assert_eq!(frame(vec![], Some(false)), (true, 1000.), "kept in range");
    }
    #[test]
    fn lines_stop_at_the_outline() {
        // A plate with a notch.
        let shape =
            vec![[0., 0.], [100., 0.], [100., 100.], [60., 100.], [60., 50.], [40., 50.], [40., 100.], [0., 100.]];
        assert_eq!(inside(&shape, 1, 75.), [[0., 40.], [60., 100.]]);
        assert_eq!(inside(&shape, 0, 50.), [[0., 50.]]);
        assert_eq!([100., 700., 1300., 6000.].map(|s| grid_step(&circle(s))), [10, 20, 50, 100]);
    }
    #[test]
    fn outline_of_a_model() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("plate.stl");
        let mesh = orca_mesh::TriangleMesh::new(orca_mesh::its_make_cube(120., 80., 3.));
        let mut bytes = vec![];
        orca_project::store_stl(&mesh, &mut bytes, true).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let shape = projection(&path).unwrap();
        assert_eq!(shape.len(), 4);
        assert!(shape.contains(&[120., 80.]) && shape.contains(&[0., 0.]));
        std::fs::write(&path, "nothing").unwrap();
        assert!(projection(&path).is_err());
    }
}
