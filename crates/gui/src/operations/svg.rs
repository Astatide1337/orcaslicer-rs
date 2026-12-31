//! `GLGizmoSVG::draw_window`: the panel of an embossed drawing. Each change makes the volume again.
use super::text::{bar, named, stepper};
use super::*;
use crate::controls::{Checkbox, Tip, row};
use crate::look::Look;
use crate::panel;
use orca_model::{ModelVolumeType as Kind, ObjectId};

const LABELS: f32 = 117.;
const INDENT: f32 = 20.;
const PREVIEW: f32 = 346.;
const MM_PER_INCH: f32 = 25.4;

pub(crate) struct SvgTool {
    pub(super) volume: ObjectId,
    path: PathBuf,
    data: Arc<[u8]>,
    /// Width and height in the world as multiples of the drawing's own.
    factor: [f64; 2],
    own: [f64; 2],
    outlines: Vec<orca_geometry::ExPolygon>,
    depth: f64,
    surface: bool,
    angle: f32,
    distance: Option<f32>,
    /// The distance that the volume has now.
    lifted: f32,
    keep_ratio: bool,
    typing: Option<&'static str>,
    revision: u64,
}

impl Default for SvgTool {
    fn default() -> Self {
        Self {
            volume: ObjectId(0),
            path: PathBuf::new(),
            data: Vec::new().into(),
            factor: [1.; 2],
            own: [0.; 2],
            outlines: vec![],
            depth: 10.,
            surface: false,
            angle: 0.,
            distance: None,
            lifted: 0.,
            keep_ratio: true,
            typing: None,
            revision: 0,
        }
    }
}

impl SvgTool {
    /// `unnamed` is what a part is called whose file is not known.
    fn settings(&self, unnamed: String) -> emboss::Settings {
        let name = self.path.file_stem().map_or(unnamed, |stem| stem.to_string_lossy().into_owned());
        let (path, data) = (self.path.clone(), self.data.clone());
        let source = emboss::Source::Svg { name, path, data, factor: self.factor };
        emboss::Settings { source, depth: self.depth, surface: self.surface }
    }

    fn take(&mut self, data: Arc<[u8]>) -> Result<(), String> {
        self.outlines = emboss::svg_outlines(&data, 1.)?;
        self.own = emboss::svg_size(&data)?;
        self.data = data;
        Ok(())
    }

    /// Reads the volume. `false` when it is no drawing that can be edited.
    pub(super) fn load(&mut self, scene: &scene::Scene, revision: u64) -> bool {
        let Some((i, j)) = emboss::find(scene, self.volume) else { return false };
        let o = &scene.model.objects[i];
        let v = &o.volumes[j];
        let Some(shape) = &v.emboss_shape else { return false };
        let Some(file) = &shape.svg_file else { return false };
        let Some(data) = &file.file_data else { return false };
        if *data != self.data && self.take(data.clone()).is_err() {
            return false;
        }
        self.path = PathBuf::from(&file.path);
        let world = o.instances[0].transform.compose(emboss::placed(v));
        self.factor = emboss::svg_factor(world, shape.scale);
        self.depth = shape.depth;
        self.surface = shape.use_surface;
        self.angle = emboss::angle(world);
        self.distance = if self.surface { None } else { emboss::distance(scene, i, j) };
        self.lifted = self.distance.unwrap_or(0.);
        self.revision = revision;
        true
    }
}

#[derive(Default)]
struct Asked {
    rebuild: bool,
    /// The change comes from a slider that is being dragged.
    slides: bool,
    kind: Option<Kind>,
    mirror: Option<usize>,
    face_camera: bool,
    change_file: bool,
    reload: bool,
    forget: bool,
    bake: bool,
    save_as: bool,
}

impl App {
    /// "Add SVG": a new part of the chosen object, or an object of its own, from a drawing on disk.
    pub(crate) fn add_svg(
        &mut self,
        path: PathBuf,
        object: Option<usize>,
        kind: Kind,
        at: Option<Spot>,
    ) -> Result<(), String> {
        let mut tool = SvgTool { path, ..Default::default() };
        let data = std::fs::read(&tool.path).map_err(|e| e.to_string())?;
        tool.take(data.into())?;
        let settings = tool.settings(self.tr("SVG shape"));
        let position = emboss_position(&self.editor.scene, &self.camera);
        let mut id = None;
        self.editor.edit(|s| {
            let made = match object {
                Some(i) => {
                    let at = at.unwrap_or_else(|| emboss::top(s, i));
                    emboss::add_part(s, i, kind, at, &settings)?
                }
                None => emboss::add_object(s, position, &settings)?,
            };
            let (i, _) = emboss::find(s, made).ok_or("No editable volume")?;
            s.selected = [i].into();
            s.focus = (s.model.objects[i].volumes.len() > 1).then_some(made);
            id = Some(made);
            Ok(())
        })?;
        tool.volume = id.ok_or("No editable volume")?;
        tool.load(&self.editor.scene, self.editor.revision);
        let i = self.editor.scene.selected.first().copied().unwrap_or(0);
        self.prepare.operation = Some((i, self.editor.revision, Operation::Svg(Box::new(tool))));
        self.view = None;
        Ok(())
    }

    fn pick_drawing(&self) -> Result<Option<PathBuf>, String> {
        let title = self.tr("Choose SVG file for emboss:");
        dialog::Chooser::new(title).kind(self.tr("SVG files")).pick("*.svg *.SVG")
    }

    /// Asks for the drawing first, as the original does, and then makes it.
    pub(crate) fn choose_svg(&mut self, object: Option<usize>, kind: Kind, at: Option<Spot>) {
        let picked = match self.emboss_fonts.chosen_drawing {
            Some(stand_in) => Ok(stand_in()),
            None => self.pick_drawing(),
        };
        match picked {
            Ok(Some(path)) => {
                if let Err(e) = self.add_svg(path, object, kind, at) {
                    self.message = self.tr(&e);
                }
            }
            Ok(None) => {}
            Err(e) => self.message = e,
        }
    }

    /// "Edit SVG": the panel of the chosen drawing.
    pub(crate) fn edit_svg(&mut self) {
        let scene = &self.editor.scene;
        let Some(&i) = scene.selected.first() else { return };
        let volumes = &scene.model.objects[i].volumes;
        let v = match scene.focus() {
            Some(id) => volumes.iter().find(|v| v.id == id),
            None => (volumes.len() == 1).then(|| &volumes[0]),
        };
        let Some(v) = v else { return };
        let mut tool = SvgTool { volume: v.id, ..Default::default() };
        if tool.load(scene, self.editor.revision) {
            self.prepare.operation = Some((i, self.editor.revision, Operation::Svg(Box::new(tool))));
        }
    }

    /// The panel. `false` when it is to close.
    pub(super) fn svg_panel(&mut self, ctx: &Context, tool: &mut SvgTool) -> bool {
        if tool.revision != self.editor.revision && !tool.load(&self.editor.scene, self.editor.revision) {
            return false;
        }
        let Some((i, j)) = emboss::find(&self.editor.scene, tool.volume) else { return false };
        let scene = &self.editor.scene;
        let other = scene
            .focus()
            .is_some_and(|id| id != tool.volume && emboss::find(scene, id).is_some_and(|f| f.0 == i && f.1 != j));
        if scene.selected.len() != 1 || !scene.selected.contains(&i) || other {
            return false;
        }
        let o = &scene.model.objects[i];
        let only = !o.volumes.iter().enumerate().any(|(k, v)| k != j && v.is_model_part());
        let kind = o.volumes[j].kind;
        let mut canvas = ctx.content_rect();
        let anchor = self.tool_anchor(canvas);
        // The original keeps the top under the toolbar and lets the bottom be cut off.
        canvas.min.y = canvas.min.y.max(anchor.y);
        let mut asked = Asked::default();
        panel::show(ctx, "svg_panel", anchor, canvas, |ui| {
            ui.set_width(PREVIEW);
            preview(ui, &tool.outlines);
            self.file_row(ui, tool, &mut asked);
            panel::separator(ui);
            ui.spacing_mut().indent = INDENT;
            ui.visuals_mut().indent_has_left_vline = false;
            ui.indent("svg rows", |ui| self.svg_rows(ui, tool, only, &mut asked));
            if !only {
                panel::separator(ui);
                self.operation_row(ui, kind, &mut asked.kind);
            }
        });
        let escaped = ctx.input(|i| i.key_pressed(Key::Escape));
        if asked.bake {
            let id = tool.volume;
            if let Err(e) = self.editor.edit(|s| {
                let (i, j) = emboss::find(s, id).ok_or("No editable volume")?;
                s.model.objects[i].volumes[j].emboss_shape = None;
                Ok(())
            }) {
                self.message = e;
            }
            return false;
        }
        self.svg_files(tool, &mut asked);
        if asked.face_camera {
            self.face_camera(tool.volume);
            tool.load(&self.editor.scene, self.editor.revision);
            asked.rebuild |= tool.surface;
        }
        if let Some(axis) = asked.mirror {
            let id = tool.volume;
            match self.editor.edit(|s| {
                let (i, j) = emboss::find(s, id).ok_or("No editable volume")?;
                let mut sides = [1.; 3];
                sides[axis] = -1.;
                let v = &mut s.model.objects[i].volumes[j];
                emboss::place(v, emboss::placed(v).compose(emboss::scaling(sides)));
                Ok(())
            }) {
                Ok(()) => {
                    tool.load(&self.editor.scene, self.editor.revision);
                    asked.rebuild |= tool.surface;
                }
                Err(e) => self.message = e,
            }
        }
        if asked.rebuild || asked.kind.is_some() {
            let (id, settings) = (tool.volume, tool.settings(self.tr("SVG shape")));
            let (turned, above) = (tool.angle, tool.distance.unwrap_or(0.));
            let from = tool.lifted;
            let kind = asked.kind.unwrap_or(kind);
            let slides = asked.slides && asked.kind.is_none();
            match self.editor.stroke(slides, |s| emboss::remake(s, id, kind, &settings, turned, [from, above])) {
                Ok(()) => {
                    tool.revision = self.editor.revision;
                    tool.lifted = above;
                }
                Err(e) => {
                    self.message = self.tr(&e);
                    tool.revision = 0;
                    tool.load(&self.editor.scene, self.editor.revision);
                }
            }
            self.view = None;
        }
        !escaped
    }

    fn svg_files(&mut self, tool: &mut SvgTool, asked: &mut Asked) {
        let from = if asked.change_file {
            self.pick_drawing().unwrap_or_else(|e| {
                self.message = e;
                None
            })
        } else {
            asked.reload.then(|| tool.path.clone())
        };
        if let Some(path) = from {
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|data| tool.take(data.into())) {
                Ok(()) => {
                    tool.path = path;
                    asked.rebuild = true;
                }
                // A file that is gone cannot be read again.
                Err(e) if asked.reload => {
                    self.message = e;
                    asked.forget = true;
                }
                Err(e) => self.message = self.tr(&e),
            }
        }
        if asked.forget {
            tool.path = PathBuf::new();
            let id = tool.volume;
            if let Err(e) = self.editor.edit(|s| {
                let (i, j) = emboss::find(s, id).ok_or("No editable volume")?;
                if let Some(file) =
                    s.model.objects[i].volumes[j].emboss_shape.as_mut().and_then(|e| e.svg_file.as_mut())
                {
                    file.path.clear();
                }
                Ok(())
            }) {
                self.message = e;
            }
            tool.revision = self.editor.revision;
        }
        if asked.save_as {
            let name = tool.path.file_name().map_or_else(|| "shape.svg".into(), |n| n.to_string_lossy().into_owned());
            match dialog::save(&name, "svg") {
                Ok(Some(path)) => {
                    if let Err(e) = std::fs::write(&path, &tool.data) {
                        self.message = e.to_string();
                    }
                }
                Ok(None) => {}
                Err(e) => self.message = e,
            }
        }
    }

    fn file_row(&mut self, ui: &mut Ui, tool: &SvgTool, asked: &mut Asked) {
        ui.horizontal(|ui| {
            let stem = tool.path.file_stem().and_then(|s| s.to_str()).map(str::to_owned);
            let stem = stem.unwrap_or_else(|| self.tr("Unknown filename"));
            let hint = self.tr("SVG file path is \"%1%\"").replace("%1%", &tool.path.to_string_lossy());
            ui.spacing_mut().item_spacing.x = 0.;
            let ink = Look::of(ui).soft;
            let name = ui.label(stem) | ui.label(RichText::new(".svg").color(ink));
            name.tip(hint);
            ui.spacing_mut().item_spacing.x = 10.;
            ui.add_space(10.);
            let path = !tool.path.as_os_str().is_empty();
            if path {
                let tip = self.tr("Reload SVG file from disk.");
                asked.reload = self.icon_button(ui, "refresh", true, false, &tip);
            }
            let button = crate::controls::ComboBox::from_id_salt("file_options").width(27.).selected_text("");
            button.show_ui(ui, |ui| {
                let change = format!("{}...", self.tr("Change file"));
                asked.change_file = row(ui, false, change).tip(self.tr("Change to another SVG file.")).clicked();
                let forget = self.tr("Forget the file path");
                let hint = self.tr("Do NOT save local path to 3MF file.\nAlso disables 'reload from disk' option.");
                ui.add_enabled_ui(path, |ui| asked.forget = row(ui, false, forget).tip(hint).clicked());
                let hint = self.tr("Bake into model as uneditable part");
                asked.bake = row(ui, false, self.tr("Bake")).tip(hint).clicked();
                let save = format!("{}...", self.tr("Save as"));
                asked.save_as = row(ui, false, save).tip(self.tr("Save as SVG file.")).clicked();
            });
        });
    }

    fn svg_rows(&mut self, ui: &mut Ui, tool: &mut SvgTool, only: bool, asked: &mut Asked) {
        ui.spacing_mut().item_spacing.y = 10.;
        let inches = self.desktop.flag("use_inches");
        let per = if inches { MM_PER_INCH } else { 1. };
        let unit = if inches { self.cat.context("inches", "in").to_owned() } else { self.tr("mm") };
        ui.horizontal(|ui| {
            named(ui, LABELS, &self.tr("Depth"), false);
            let mut value = tool.depth as f32 / per;
            if stepper(ui, &mut value, [1., 10.], if inches { 2 } else { 1 }, &unit) {
                tool.depth = f64::from(value * per).clamp(0.01, 1e4);
                asked.rebuild = true;
            }
        });
        self.size_row(ui, tool, per, &unit, asked);
        ui.add_enabled_ui(tool.surface || !only, |ui| {
            ui.horizontal(|ui| {
                named(ui, LABELS, &self.tr("Use surface"), false);
                if ui.add(Checkbox::without_text(&mut tool.surface)).changed() {
                    tool.distance = None;
                    asked.rebuild = true;
                }
            });
        });
        ui.add_enabled_ui(!tool.surface && !only, |ui| {
            ui.horizontal(|ui| {
                named(ui, LABELS, &self.tr("From surface"), tool.distance.is_some());
                let mut value = tool.distance.unwrap_or(0.) / per;
                let limit = 2. * tool.depth as f32 / per;
                let text = format!("{value:.2} {unit}");
                let before = value;
                let hint = self.tr("Distance of the center of the SVG to the model surface.");
                let held = ui.scope(|ui| bar(ui, "From surface", &mut tool.typing, &mut value, -limit..=limit, &text));
                held.response.tip(hint);
                if value != before {
                    asked.slides = held.inner;
                    tool.distance = (value != 0.).then_some(value * per);
                    asked.rebuild = true;
                }
                let tip = self.tr("Reset distance");
                if tool.distance.is_some() && self.icon_button(ui, "undo", true, true, &tip) {
                    tool.distance = None;
                    asked.rebuild = true;
                }
            });
        });
        ui.horizontal(|ui| {
            let turned = tool.angle.abs() > 1e-3;
            named(ui, LABELS - if only { 0. } else { 30. }, &self.tr("Rotation"), turned);
            if !only {
                let upright = !self.emboss_fonts.free;
                let tip = self.tr("Lock/unlock rotation angle when dragging above the surface.");
                if self.icon_button(ui, if upright { "lock_closed" } else { "lock_open" }, true, false, &tip) {
                    self.emboss_fonts.free = upright;
                }
            }
            let mut value = tool.angle;
            let text = format!("{value:.2} °");
            let hint = self.tr("Rotate text Clockwise.");
            let held = ui.scope(|ui| bar(ui, "Rotation", &mut tool.typing, &mut value, -180.0..=180.0, &text));
            held.response.tip(hint);
            if value != tool.angle {
                asked.slides = held.inner;
                tool.angle = value;
                asked.rebuild = true;
            }
            let tip = self.tr("Reset rotation");
            if turned && self.icon_button(ui, "undo", true, true, &tip) {
                tool.angle = 0.;
                asked.rebuild = true;
            }
        });
        ui.horizontal(|ui| {
            named(ui, LABELS, &self.tr("Mirror"), false);
            for (axis, icon, label) in
                [(0, "reflection_x", "Mirror vertically"), (1, "reflection_y", "Mirror horizontally")]
            {
                let tip = self.tr(label);
                if self.icon_button(ui, icon, true, false, &tip) {
                    asked.mirror = Some(axis);
                }
            }
        });
        asked.face_camera = ui.button(self.tr("Face the camera")).clicked();
    }

    /// One slider for both sides while their ratio is kept, else a field for each.
    fn size_row(&mut self, ui: &mut Ui, tool: &mut SvgTool, per: f32, unit: &str, asked: &mut Asked) {
        let changed = tool.factor.iter().any(|f| (f - 1.).abs() > 1e-4);
        ui.horizontal(|ui| {
            named(ui, LABELS - 30., &self.tr("Size"), changed);
            let tip = self.tr("Lock/unlock the aspect ratio of the SVG.");
            if self.icon_button(ui, if tool.keep_ratio { "lock_closed" } else { "lock_open" }, true, false, &tip) {
                tool.keep_ratio = !tool.keep_ratio;
            }
            let [mut w, mut h] = [0, 1].map(|k| (tool.factor[k] * tool.own[k]) as f32 / per);
            if tool.keep_ratio {
                let text = format!("{w:.2} x {h:.2} {unit}");
                let before = w;
                let range = if per == 1. { 5.0..=100. } else { 0.1..=4. };
                let held = bar(ui, "Size", &mut tool.typing, &mut w, range, &text);
                if w != before && w > 0. {
                    asked.slides = held;
                    let ratio = f64::from(w / before);
                    tool.factor = tool.factor.map(|f| f * ratio);
                    asked.rebuild = true;
                }
            } else {
                for (k, value, label) in [(0, &mut w, "Width of SVG."), (1, &mut h, "Height of SVG.")] {
                    let field = DragValue::new(value)
                        .speed(0.)
                        .fixed_decimals(1)
                        .suffix(format!(" {unit}"))
                        .update_while_editing(false);
                    if ui.add_sized([79., 28.], field).tip(self.tr(label)).changed() && *value > 0. {
                        tool.factor[k] = f64::from(*value * per) / tool.own[k].max(f64::EPSILON);
                        asked.rebuild = true;
                    }
                }
            }
            let tip = self.tr("Reset scale");
            if changed && self.icon_button(ui, "undo", true, true, &tip) {
                tool.factor = [1.; 2];
                asked.rebuild = true;
            }
        });
    }
}

/// The filled outlines, as large as the box allows.
fn preview(ui: &mut Ui, outlines: &[orca_geometry::ExPolygon]) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(PREVIEW), Sense::hover());
    let points: Vec<_> = outlines
        .iter()
        .flat_map(|p| std::iter::once(&p.contour).chain(&p.holes))
        .flat_map(|r| r.points.iter().copied())
        .collect();
    let span = points.iter().map(|p| p.x.abs().max(p.y.abs())).max().unwrap_or(0);
    if span == 0 {
        return;
    }
    let fit = PREVIEW / (2. * span as f32);
    let mut mesh = egui::Mesh::default();
    let colour = Color32::from_gray(200);
    for p in &points {
        mesh.colored_vertex(rect.center() + vec2(p.x as f32, -p.y as f32) * fit, colour);
    }
    for t in orca_geometry::triangulation::triangulate_expolygons(outlines) {
        mesh.add_triangle(t[0] as u32, t[1] as u32, t[2] as u32);
    }
    ui.painter().add(Shape::mesh(mesh));
}
