//! `GLGizmoSVG::draw_window`: the panel of an embossed drawing. Each change makes the volume again.
use super::text::{MM_PER_INCH, Mark, named};
use super::*;
use crate::look::{Look, TEAL};
use crate::panel::{
    self, Format,
    im::{self, Im, MARGIN},
};
use orca_model::{ModelVolumeType as Kind, ObjectId};

/// `GuiCfg::icon_width`
const ICON: f32 = 16.;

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
        emboss::Settings { source, depth: self.depth, surface: self.surface, above: 0. }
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
        let at = at.or_else(|| self.facing(object?));
        self.editor.edit(|s| {
            let made = match object {
                Some(i) => emboss::add_part(s, i, kind, at, &settings)?,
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
        let canvas = ctx.content_rect();
        let anchor = self.tool_anchor(canvas);
        let mut asked = Asked::default();
        let listed = Popup::is_any_open(ctx);
        im::show_tall(ctx, "svg_panel", (anchor, canvas), |im| {
            im.pad = vec2(4., 5.);
            let names = ["Depth", "Use surface", "From surface", "Mirror"].map(|n| self.tr(n));
            let locked = ["Size", "Rotation"].map(|n| self.tr(n));
            let widest = im.widest(names.iter().map(String::as_str));
            let widest = widest.max(im.widest(locked.iter().map(String::as_str)) + ICON + 30.);
            let (input, wide) = (MARGIN.x + widest + 10. + ICON, 12. * im.width("M"));
            preview(im, &tool.outlines, ((wide + input + ICON + 10.) / 8.).round() * 8.);
            self.file_row(im, tool, wide, &mut asked);
            im.separator();
            im.indent = ICON;
            im.at.x += ICON;
            self.svg_rows(im, tool, (input, wide), only, &mut asked);
            im.indent = 0.;
            im.at.x -= ICON;
            if !only {
                im.separator();
                self.operation_row(im, kind, &mut asked.kind);
            }
        });
        let escaped = !listed && ctx.input(|i| i.key_pressed(Key::Escape));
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
            match self.editor.stroke(slides, |s| emboss::remake(s, id, kind, &settings, turned, [from, above], true)) {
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

    fn file_row(&mut self, im: &mut Im<'_>, tool: &SvgTool, wide: f32, asked: &mut Asked) {
        let canvas = im.ui.ctx().content_rect();
        let stem = tool.path.file_stem().and_then(|s| s.to_str()).map(str::to_owned);
        let stem = stem.unwrap_or_else(|| self.tr("Unknown filename"));
        let hint = self.tr("SVG file path is \"%1%\"").replace("%1%", &tool.path.to_string_lossy());
        im.align();
        let r = im.text(&fonts::truncated(im.ui, &stem, wide));
        im.same_line_after(0.);
        // `ImGuiWrapper::COL_GREY_LIGHT`
        let r = r | im.coloured(".svg", Color32::from_gray(102));
        panel::tip(&r, canvas, &hint);
        let path = !tool.path.as_os_str().is_empty();
        if path {
            im.same_line(0.);
            let tip = self.tr("Reload SVG file from disk.");
            asked.reload = self.mark_in(im, "refresh", ICON, Mark::Usable, &tip);
        }
        im.same_line(0.);
        let rows = [
            ("open", format!("{}...", self.tr("Change file")), "Change to another SVG file.", true),
            (
                "burn",
                self.tr("Forget the file path"),
                "Do NOT save local path to 3MF file.\nAlso disables 'reload from disk' option.",
                path,
            ),
            ("burn", self.tr("Bake"), "Bake into model as uneditable part", true),
            ("save", format!("{}...", self.tr("Save as")), "Save as SVG file.", true),
        ];
        let icons = rows.each_ref().map(|(icon, ..)| self.icon(&format!("{icon}:white")));
        let picked = im.arrow_list("file_options", |ui| {
            let wide = rows.iter().map(|(_, text, ..)| panel::width(ui, text)).fold(0., f32::max) + ICON + 10.;
            let mut picked = None;
            for (i, ((_, text, hint, on), icon)) in rows.iter().zip(icons).enumerate() {
                let (row, r) = ui.allocate_exact_size(vec2(wide, im::FONT), Sense::click());
                let ink = panel::ink(Look::of(ui));
                if let Some(icon) = icon {
                    let tint = if *on { TEAL } else { Look::of(ui).soft.gamma_multiply(0.6) };
                    icon.tint(tint).paint_at(ui, Rect::from_min_size(row.min + vec2(0., 1.), Vec2::splat(ICON)));
                }
                let ink = if *on { ink } else { ink.gamma_multiply(0.5) };
                let at = row.left_center() + vec2(ICON + 10., 1.);
                ui.painter().text(at, Align2::LEFT_CENTER, text, FontId::proportional(panel::TEXT), ink);
                r.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, *on, false, text));
                if *on {
                    panel::tip_over(&r, canvas, &self.tr(hint));
                }
                if r.clicked() && *on {
                    picked = Some(i);
                    ui.close();
                }
            }
            picked
        });
        asked.change_file = picked == Some(0);
        asked.forget = picked == Some(1);
        asked.bake = picked == Some(2);
        asked.save_as = picked == Some(3);
    }

    /// The arrow at the left end of a row that puts its value back
    fn put_back(&mut self, im: &mut Im<'_>, tip: &str) -> bool {
        im.same_line(MARGIN.x);
        let tip = self.tr(tip);
        self.mark_in(im, "undo", ICON, Mark::On, &tip)
    }

    fn lock(&mut self, im: &mut Im<'_>, input: f32, closed: &mut bool, tip: &str) {
        im.same_line(input - ICON - 20.);
        let tip = self.tr(tip);
        if self.mark_in(im, if *closed { "lock_closed" } else { "lock_open" }, ICON, Mark::Usable, &tip) {
            *closed = !*closed;
        }
    }

    fn svg_rows(
        &mut self,
        im: &mut Im<'_>,
        tool: &mut SvgTool,
        (input, wide): (f32, f32),
        only: bool,
        asked: &mut Asked,
    ) {
        let canvas = im.ui.ctx().content_rect();
        let inches = self.desktop.flag("use_inches");
        let per = if inches { MM_PER_INCH } else { 1. };
        let unit = if inches { " in" } else { " mm" };
        let (icon, edit) = (self.icon("edit_button:white"), self.tr("Edit"));
        let edit = || (icon.clone(), edit.as_str());
        named(im, &self.tr("Depth"), false, input);
        let format = Format { decimals: if inches { 2 } else { 1 }, unit, centred: false };
        // The depth is shown as thick as the part is in the world.
        let scale = emboss::find(&self.editor.scene, tool.volume).map_or(1., |(i, j)| {
            let o = &self.editor.scene.model.objects[i];
            emboss::axis(o.instances[0].transform.compose(emboss::placed(&o.volumes[j])), 2).length()
        });
        let shown = scale / f64::from(per);
        if let Some(next) = im.stepped("Depth", tool.depth * shown, wide, format, [1., 10.]) {
            tool.depth = (next / shown).clamp(0.01, 1e4);
            asked.rebuild = true;
        }
        self.size_row(im, tool, (input, wide), per, asked);
        im.disabled(!tool.surface && only, |im| {
            named(im, &self.tr("Use surface"), false, input);
            if im.check("", &mut tool.surface).changed() {
                tool.distance = None;
                asked.rebuild = true;
            }
        });
        im.disabled(tool.surface || only, |im| {
            named(im, &self.tr("From surface"), tool.distance.is_some(), input);
            let mut value = tool.distance.unwrap_or(0.) / per;
            let limit = 2. * tool.depth as f32 / per;
            let format = Format { decimals: if inches { 3 } else { 2 }, unit, centred: true };
            let slide = im.grab("From surface", &mut value, -limit..=limit, wide, (format, None), edit());
            panel::tip(&slide.r, canvas, &self.tr("Distance of the center of the SVG to the model surface."));
            if slide.changed {
                asked.slides = !slide.stopped;
                tool.distance = (value != 0.).then_some(value * per);
                asked.rebuild = true;
            }
            if tool.distance.is_some() && self.put_back(im, "Reset distance") {
                tool.distance = None;
                asked.rebuild = true;
            }
        });
        let turned = tool.angle.abs() > 1e-3;
        named(im, &self.tr("Rotation"), turned, input);
        let mut value = tool.angle;
        let format = Format { decimals: 2, unit: " °", centred: true };
        let slide = im.grab("Rotation", &mut value, -180.0..=180.0, wide, (format, None), edit());
        panel::tip(&slide.r, canvas, &self.tr("Rotate text Clockwise."));
        if slide.changed {
            asked.slides = !slide.stopped;
            tool.angle = value;
            asked.rebuild = true;
        }
        if turned && self.put_back(im, "Reset rotation") {
            tool.angle = 0.;
            asked.rebuild = true;
        }
        if !only {
            let mut upright = !self.emboss_fonts.free;
            self.lock(im, input, &mut upright, "Lock/unlock rotation angle when dragging above the surface.");
            self.emboss_fonts.free = !upright;
        }
        named(im, &self.tr("Mirror"), false, input);
        for (axis, icon, label) in
            [(0, "reflection_x", "Mirror vertically"), (1, "reflection_y", "Mirror horizontally")]
        {
            if axis > 0 {
                im.same_line(0.);
            }
            let tip = self.tr(label);
            if self.mark_in(im, icon, ICON, Mark::Usable, &tip) {
                asked.mirror = Some(axis);
            }
        }
        asked.face_camera = im.button(&self.tr("Face the camera"), true).clicked();
    }

    /// One slider for both sides while their ratio is kept, else a field for each.
    fn size_row(
        &mut self,
        im: &mut Im<'_>,
        tool: &mut SvgTool,
        (input, wide): (f32, f32),
        per: f32,
        asked: &mut Asked,
    ) {
        let canvas = im.ui.ctx().content_rect();
        let changed = tool.factor.iter().any(|f| (f - 1.).abs() > 1e-4);
        let r = named(im, &self.tr("Size"), changed, input);
        let points = tool.outlines.iter().flat_map(|e| std::iter::once(&e.contour).chain(&e.holes));
        let points: usize = points.map(|ring| ring.points.len()).sum();
        let hint = self.tr("Scale also changes amount of curve samples (%1%)").replace("%1%", &points.to_string());
        panel::tip(&r, canvas, &hint);
        let [mut w, h] = [0, 1].map(|k| (tool.factor[k] * tool.own[k]) as f32 / per);
        // A change that is too small or too large is left out.
        let fits = |ratio: f64| (ratio - 1.).abs() >= 1e-5 && (1e-4..=1e4).contains(&ratio);
        if tool.keep_ratio {
            let unit = if per == 1. { self.tr("mm") } else { self.cat.context("inches", "in").to_owned() };
            let text = format!("{w:.2} x {h:.2} {unit}");
            let before = w;
            let range = if per == 1. { 5.0..=100. } else { 0.1..=4. };
            let (icon, tip) = (self.icon("edit_button:white"), self.tr("Edit"));
            let format = (Format { decimals: 2, unit: "", centred: true }, Some(text.as_str()));
            let slide = im.grab("Size", &mut w, range, wide, format, (icon, &tip));
            let ratio = f64::from(w / before);
            if slide.changed && fits(ratio) {
                asked.slides = !slide.stopped;
                tool.factor = tool.factor.map(|f| f * ratio);
                asked.rebuild = true;
            }
        } else {
            let (space, unit) = (0.5 * ICON, if per == 1. { " mm" } else { " in" });
            let half = 0.5 * (wide - space);
            let format = Format { decimals: if per == 1. { 1 } else { 2 }, unit, centred: false };
            for (k, value, label) in [(0, w, "Width of SVG."), (1, h, "Height of SVG.")] {
                if k == 1 {
                    im.same_line(input + half + space);
                }
                let (r, next) = im.field_in(label, f64::from(value), half, format);
                panel::tip(&r, canvas, &self.tr(label));
                if let Some(next) = next.filter(|n| fits(n / f64::from(value))) {
                    tool.factor[k] *= next / f64::from(value);
                    asked.rebuild = true;
                }
            }
        }
        let mut kept = tool.keep_ratio;
        self.lock(im, input, &mut kept, "Lock/unlock the aspect ratio of the SVG.");
        tool.keep_ratio = kept;
        if changed && self.put_back(im, "Reset scale") {
            tool.factor = [1.; 2];
            asked.rebuild = true;
        }
    }
}

/// The filled outlines, as large as the box allows.
fn preview(im: &mut Im<'_>, outlines: &[orca_geometry::ExPolygon], side: f32) {
    let rect = im.dummy(Vec2::splat(side));
    let points: Vec<_> = outlines
        .iter()
        .flat_map(|p| std::iter::once(&p.contour).chain(&p.holes))
        .flat_map(|r| r.points.iter().copied())
        .collect();
    let mut bounds = Rect::NOTHING;
    for p in &points {
        bounds.extend_with(pos2(p.x as f32, -p.y as f32));
    }
    let span = bounds.size().max_elem();
    if points.is_empty() || span <= 0. {
        return;
    }
    let fit = side / span;
    let mut mesh = egui::Mesh::default();
    for p in &points {
        let at = rect.center() + (pos2(p.x as f32, -p.y as f32) - bounds.center()) * fit;
        mesh.colored_vertex(at, Color32::from_gray(201));
    }
    for t in orca_geometry::triangulation::triangulate_expolygons(outlines) {
        mesh.add_triangle(t[0] as u32, t[1] as u32, t[2] as u32);
    }
    im.ui.painter().add(Shape::mesh(mesh));
}
