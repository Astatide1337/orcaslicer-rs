//! `GLGizmoSVG::draw_window`: the panel of an embossed drawing. Each change makes the volume again.
use super::text::{MM_PER_INCH, Mark, named};
use super::*;
use crate::look::{Look, TEAL};
use crate::panel::{
    self, Format,
    im::{self, Im, MARGIN},
};
use orca_config::cxx::format_g;
use orca_edit::emboss::drawing::Drawn;
use orca_model::{ModelVolumeType as Kind, ObjectId};
use orca_project::nanosvg::{self, Image, Paint};

/// `GuiCfg::icon_width`
const ICON: f32 = 16.;

pub(crate) struct SvgTool {
    pub(super) volume: ObjectId,
    path: PathBuf,
    data: Arc<[u8]>,
    /// Width and height in the world as multiples of the drawing's own.
    factor: [f64; 2],
    own: [f64; 2],
    image: Image,
    /// The shapes, as fine as `factor` needs them.
    shapes: Vec<Drawn>,
    /// What is wrong with the shapes, by their ids. Empty when nothing is.
    warnings: Vec<String>,
    picture: Option<TextureHandle>,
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
            image: Image::default(),
            shapes: vec![],
            warnings: vec![],
            picture: None,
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

    /// `get_scale_for_tolerance`
    fn scale(&self) -> f64 {
        self.factor[0].max(self.factor[1])
    }

    fn take(&mut self, data: Arc<[u8]>) -> Result<(), String> {
        let image = nanosvg::parse(&data, "mm", 96.);
        self.shapes = emboss::drawn(&image, self.scale())?;
        self.own = emboss::size(&self.shapes);
        (self.image, self.data) = (image, data);
        Ok(())
    }

    /// Reads the volume. `false` when it is no drawing that can be edited.
    pub(super) fn load(&mut self, scene: &scene::Scene, revision: u64, cat: &orca_i18n::Language) -> bool {
        let Some((i, j)) = emboss::find(scene, self.volume) else { return false };
        let o = &scene.model.objects[i];
        let v = &o.volumes[j];
        let Some(shape) = &v.emboss_shape else { return false };
        let Some(file) = &shape.svg_file else { return false };
        let Some(data) = &file.file_data else { return false };
        self.path = PathBuf::from(&file.path);
        let world = o.instances[0].transform.compose(emboss::placed(v));
        let before = std::mem::replace(&mut self.factor, emboss::svg_factor(world, shape.scale));
        if (*data != self.data || before != self.factor) && self.take(data.clone()).is_err() {
            return false;
        }
        self.warnings = warnings(&self.image, &self.shapes, shape.is_healed, self.scale(), cat);
        self.picture = None;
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
    /// Why a file is no drawing, `select_shape`.
    fn drawing(&self, path: &Path) -> Result<Arc<[u8]>, String> {
        let file = path.to_string_lossy();
        let wrong = |text| Err(self.tr(text).replace("%1%", &file));
        if !path.exists() {
            return wrong("File does NOT exist (%1%).");
        }
        if !file.to_ascii_lowercase().ends_with(".svg") {
            return wrong("Filename has to end with \".svg\" but you selected %1%");
        }
        let Ok(data) = std::fs::read(path) else { return wrong("Nano SVG parser can't load from file (%1%).") };
        match emboss::drawn(&nanosvg::parse(&data, "mm", 96.), 1.) {
            Ok(_) => Ok(data.into()),
            Err(_) => wrong("SVG file does NOT contain a single path to be embossed (%1%)."),
        }
    }

    /// "Add SVG": a new part of the chosen object, or an object of its own, from a drawing on disk.
    pub(crate) fn add_svg(
        &mut self,
        path: PathBuf,
        object: Option<usize>,
        kind: Kind,
        at: Option<Spot>,
    ) -> Result<(), String> {
        let position = emboss_position(&self.editor.scene, self.camera.middle());
        self.add_svg_at(path, object, kind, at, position)
    }

    /// `position` is for a new object.
    pub(crate) fn add_svg_at(
        &mut self,
        path: PathBuf,
        object: Option<usize>,
        kind: Kind,
        at: Option<Spot>,
        position: [f64; 3],
    ) -> Result<(), String> {
        let data = self.drawing(&path)?;
        let mut tool = SvgTool { path, ..Default::default() };
        tool.take(data)?;
        let settings = tool.settings(self.tr("SVG shape"));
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
        tool.load(&self.editor.scene, self.editor.revision, &self.cat);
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
                    self.connection_error(self.tr(&e));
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
        if tool.load(scene, self.editor.revision, &self.cat) {
            self.prepare.operation = Some((i, self.editor.revision, Operation::Svg(Box::new(tool))));
        }
    }

    /// The panel. `false` when it is to close.
    pub(super) fn svg_panel(&mut self, ctx: &Context, tool: &mut SvgTool) -> bool {
        if tool.revision != self.editor.revision && !tool.load(&self.editor.scene, self.editor.revision, &self.cat) {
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
            preview(im, tool, ((wide + input + ICON + 10.) / 8.).round() * 8.);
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
            tool.load(&self.editor.scene, self.editor.revision, &self.cat);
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
                    tool.load(&self.editor.scene, self.editor.revision, &self.cat);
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
                    tool.load(&self.editor.scene, self.editor.revision, &self.cat);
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
            if asked.reload && !path.exists() {
                asked.forget = true;
            } else {
                match self.drawing(&path).and_then(|data| tool.take(data)) {
                    Ok(()) => {
                        tool.path = path;
                        asked.rebuild = true;
                    }
                    Err(e) => self.connection_error(e),
                }
            }
        }
        if asked.save_as {
            let name = tool.path.file_stem().map(|n| n.to_string_lossy()).unwrap_or_default();
            let dialog = dialog::Chooser::new(self.tr("Save SVG file")).kind(self.tr("SVG files"));
            match dialog.save(&format!("{name}.svg"), "svg") {
                Ok(Some(path)) => match std::fs::write(&path, &tool.data) {
                    Ok(()) => (tool.path, asked.forget) = (path, true),
                    Err(e) => self.message = e.to_string(),
                },
                Ok(None) => {}
                Err(e) => self.message = e,
            }
        } else if asked.forget {
            tool.path = PathBuf::new();
        }
        if asked.forget {
            let path = tool.path.to_string_lossy().into_owned();
            let id = tool.volume;
            if let Err(e) = self.editor.edit(|s| {
                let (i, j) = emboss::find(s, id).ok_or("No editable volume")?;
                if let Some(file) =
                    s.model.objects[i].volumes[j].emboss_shape.as_mut().and_then(|e| e.svg_file.as_mut())
                {
                    file.path = path;
                }
                Ok(())
            }) {
                self.message = e;
            }
            tool.revision = self.editor.revision;
        }
    }

    fn file_row(&mut self, im: &mut Im<'_>, tool: &SvgTool, wide: f32, asked: &mut Asked) {
        let canvas = im.ui.ctx().content_rect();
        let stem = tool.path.file_stem().and_then(|s| s.to_str()).map(str::to_owned);
        let stem = stem.unwrap_or_else(|| self.tr("Unknown filename"));
        let hint = self.tr("SVG file path is \"%1%\"").replace("%1%", &tool.path.to_string_lossy());
        if !tool.warnings.is_empty() {
            let r = im.symbol("warnings", self.icon("obj_warning"), ICON, false);
            let all: Vec<_> = tool.warnings.iter().filter(|w| !w.is_empty()).map(String::as_str).collect();
            panel::tip(&r, canvas, &all.join("\n"));
            im.same_line(0.);
        }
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
        let rings = tool.shapes.iter().flat_map(|d| &d.shape).flat_map(|e| e.contours());
        let points: usize = rings.map(|ring| ring.points.len()).sum();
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

/// `create_shape_warnings`
fn warnings(image: &Image, shapes: &[Drawn], healed: bool, scale: f64, cat: &orca_i18n::Language) -> Vec<String> {
    let mut all = vec![];
    let mut add = |i: usize, text: String| {
        all.resize(2 * image.shapes.len(), String::new());
        let one: &mut String = &mut all[i];
        *one = if one.is_empty() { text } else { format!("{one}\n{text}") };
    };
    if !healed {
        for d in shapes.iter().filter(|d| !d.healed) {
            add(d.id, cat.tr("Path can't be healed from self-intersection and multiple points.").into());
        }
        add(0, cat.tr("Final shape contains self-intersection or multiple points with same coordinate.").into());
    }
    for (i, s) in image.shapes.iter().enumerate() {
        let named = |text, more: &str| cat.tr(text).replace("%1%", &s.id).replace("%2%", more);
        if !s.visible {
            add(2 * i, named("Shape is marked as invisible (%1%).", ""));
            continue;
        }
        let wrong = |paint, gradient: &str, undefined, open: bool| {
            let mut out = vec![];
            if s.opacity - 1. + 1e-4 <= 0. {
                out.push(cat.tr("Opacity (%1%)").replace("%1%", &format_g(f64::from(s.opacity), 6)));
            }
            if !gradient.is_empty() {
                out.push(cat.tr("Color gradient (%1%)").replace("%1%", gradient));
            }
            match paint {
                Paint::Named => out.push(cat.tr(undefined).into()),
                Paint::LinearGradient if gradient.is_empty() => out.push(cat.tr("Linear gradient").into()),
                Paint::RadialGradient if gradient.is_empty() => out.push(cat.tr("Radial gradient").into()),
                _ => {}
            }
            if open {
                out.push(cat.tr("Open filled path").into());
            }
            out.join(", ")
        };
        if s.fill != Paint::None {
            let open = !s.paths.last().is_some_and(|p| p.closed);
            let text = wrong(s.fill, &s.fill_gradient, "Undefined fill type", open);
            if !text.is_empty() {
                add(2 * i, named("Fill of shape (%1%) contains unsupported: %2%.", &text));
            }
        }
        if s.stroke_width <= 1e-3 * scale as f32 {
            add(2 * i, named("Stroke of shape (%1%) is too thin (minimal width is %2% mm).", "0.001"));
        } else if s.stroke != Paint::None {
            let text = wrong(s.stroke, &s.stroke_gradient, "Undefined stroke type", false);
            if !text.is_empty() {
                add(2 * i + 1, named("Stroke of shape (%1%) contains unsupported: %2%.", &text));
            }
        }
    }
    all
}

/// `init_texture`: the shapes in gray, and a line around each that something is wrong with.
fn picture(tool: &SvgTool, side: f32) -> Option<egui::ColorImage> {
    use resvg::tiny_skia::{FillRule, Mask, Paint, PathBuilder, Pixmap, Stroke, Transform};
    let points: Vec<_> = tool.shapes.iter().flat_map(|d| &d.shape).flat_map(|e| &e.contour.points).copied().collect();
    if points.is_empty() {
        return None;
    }
    let bounds = orca_geometry::BoundingBox::from_points(&points, true);
    let size = bounds.size();
    let fit = f64::from(side) / size.x.max(size.y) as f64;
    let [wide, high] = [size.x, size.y].map(|v| (v as f64 * fit).ceil());
    let mut image = Pixmap::new(wide as u32, high as u32)?;
    let path = |shape: &[orca_geometry::ExPolygon]| {
        let mut path = PathBuilder::new();
        for ring in shape.iter().flat_map(|e| e.contours()) {
            for (i, p) in ring.points.iter().enumerate() {
                let p = *p - bounds.min;
                let (x, y) = ((p.x as f64 * fit) as f32, (high - p.y as f64 * fit) as f32);
                if i == 0 { path.move_to(x, y) } else { path.line_to(x, y) }
            }
            path.close();
        }
        path.finish()
    };
    let paint = |[r, g, b]: [u8; 3]| {
        let mut paint = Paint { anti_alias: true, ..Default::default() };
        paint.set_color_rgba8(r, g, b, 255);
        paint
    };
    let warned = |d: &Drawn| tool.warnings.get(d.id).is_some_and(|w| !w.is_empty());
    let bad = tool.shapes.iter().filter(|d| !d.healed).map(|d| (d, [237, 28, 36]));
    let warned = tool.shapes.iter().filter(|d| warned(d)).map(|d| (d, [237, 107, 33]));
    let all: Vec<_> = tool.shapes.iter().flat_map(|d| d.shape.iter().cloned()).collect();
    if let Some(path) = path(&orca_geometry::union_ex(&all)) {
        image.fill_path(&path, &paint([201; 3]), FillRule::EvenOdd, Transform::identity(), None);
    }
    // Two pixels wide, inside of the shape
    let stroke = Stroke { width: 4., ..Default::default() };
    for (d, colour) in bad.chain(warned) {
        if let Some(path) = path(&d.shape) {
            let mut inside = Mask::new(wide as u32, high as u32)?;
            inside.fill_path(&path, FillRule::EvenOdd, true, Transform::identity());
            image.stroke_path(&path, &paint(colour), &stroke, Transform::identity(), Some(&inside));
        }
    }
    Some(egui::ColorImage::from_rgba_premultiplied([wide as usize, high as usize], image.data()))
}

/// `draw_preview`: as large as the box allows.
fn preview(im: &mut Im<'_>, tool: &mut SvgTool, side: f32) {
    let rect = im.dummy(Vec2::splat(side));
    let ctx = im.ui.ctx().clone();
    let dense = ctx.pixels_per_point();
    if tool.picture.is_none()
        && let Some(image) = picture(tool, side * dense)
    {
        tool.picture = Some(ctx.load_texture("drawing", image, TextureOptions::LINEAR));
    }
    if let Some(picture) = &tool.picture {
        let size = picture.size_vec2() / dense;
        let at = rect.min + ((rect.size() - size) / 2.).floor();
        let all = Rect::from_min_max(Pos2::ZERO, pos2(1., 1.));
        im.ui.painter().image(picture.id(), Rect::from_min_size(at, size), all, Color32::WHITE);
    }
}
