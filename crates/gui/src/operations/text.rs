//! `GLGizmoEmboss::draw_window`: the Text panel. Each change makes the volume again.
use super::styles::{Prompt, Style, Styles};
use super::*;
use crate::controls::Modal;
use crate::look::{Look, TEAL};
use crate::panel::{
    self, Format,
    im::{self, Im, MARGIN},
};
use orca_model::{HorizontalAlign as H, ModelVolumeType as Kind, ObjectId, VerticalAlign as V};

/// `ImGuiWrapper::COL_MODIFIED`
const MODIFIED: Color32 = Color32::from_rgb(253, 111, 40);
/// `GuiCfg::icon_width` and `indent`
const ICON: f32 = 18.;
const INDENT: f32 = 20.;
pub(super) const MM_PER_INCH: f32 = 25.4;

/// A text that waits for the fonts to be listed.
#[derive(Clone, Copy)]
pub(crate) struct Create {
    /// The object that gets the part. Without one the text is an object of its own.
    pub object: Option<usize>,
    pub kind: Kind,
    pub at: Option<Spot>,
}

pub(crate) struct TextTool {
    pub(super) create: Option<Create>,
    pub(super) volume: ObjectId,
    pub(super) layout: Layout,
    pub(super) font: PathBuf,
    pub(super) text: String,
    size: f32,
    depth: f64,
    surface: bool,
    angle: f32,
    distance: Option<f32>,
    /// The distance that the volume has now.
    lifted: f32,
    /// How the text is written in the input, and for which font and letters that was found out
    written: Option<(PathBuf, u32, String, Written)>,
    revision: u64,
    /// The pointer is over "Per glyph", which shows the rings that the letters would follow.
    preview: bool,
    /// The rings at a revision of the scene
    guides: Option<(u64, Vec<crate::render::Corner>)>,
}

impl Default for TextTool {
    fn default() -> Self {
        Self {
            create: None,
            volume: ObjectId(0),
            layout: Default::default(),
            font: PathBuf::new(),
            text: String::new(),
            size: 10.,
            depth: 1.,
            surface: false,
            angle: 0.,
            distance: None,
            lifted: 0.,
            written: None,
            revision: 0,
            preview: false,
            guides: None,
        }
    }
}

/// What the panel asks for in a frame.
#[derive(Default)]
struct Asked {
    rebuild: bool,
    /// Only the place of the volume changes.
    place: bool,
    /// The change comes from a slider that is being dragged.
    slides: bool,
    kind: Option<Kind>,
    style: Option<super::styles::Action>,
    face_camera: bool,
    done: bool,
}

impl TextTool {
    pub(super) fn guides(&self) -> Option<&Vec<crate::render::Corner>> {
        self.guides.as_ref().map(|g| &g.1)
    }

    pub(super) fn settings(&self) -> emboss::Settings {
        let mut config = self.layout.config(&self.font, &self.text, self.size);
        if config.name.is_empty() {
            config.name = "font_name".into();
        }
        let source = emboss::Source::Text { config, font: self.font.clone() };
        emboss::Settings { source, depth: self.depth, surface: self.surface, above: self.distance.unwrap_or(0.) }
    }

    /// Reads the volume, `set_volume_by_selection`. `false` when it is no text.
    pub(super) fn load(&mut self, scene: &scene::Scene, revision: u64) -> bool {
        let Some((i, j)) = emboss::find(scene, self.volume) else { return false };
        let o = &scene.model.objects[i];
        let v = &o.volumes[j];
        let Some(config) = &v.text_configuration else { return false };
        let shape = v.emboss_shape.as_ref();
        let name = self.layout.metadata.as_ref().map(|c| c.name.clone());
        if self.text != config.text || name.as_deref() != Some(&config.name) || self.revision != revision {
            self.layout.load(config);
        }
        self.text.clone_from(&config.text);
        self.size = config.size_in_mm;
        self.depth = shape.map_or(1., |s| s.depth);
        self.surface = shape.is_some_and(|s| s.use_surface);
        self.angle = emboss::angle(o.instances[0].transform.compose(emboss::placed(v)));
        self.distance = if self.surface { None } else { emboss::distance(scene, i, j) };
        self.lifted = self.distance.unwrap_or(0.);
        self.revision = revision;
        true
    }

    /// The settings as a style of the list would keep them.
    fn current(&self) -> Style {
        let mut style = Style::new(self.layout.config(&self.font, "", self.size), self.depth, self.surface);
        style.angle = (self.angle != 0.).then(|| -self.angle.to_radians());
        style.distance = self.distance;
        style
    }

    fn take(&mut self, style: &Style) {
        self.layout.load(&style.config);
        self.size = style.config.size_in_mm;
        self.depth = style.depth;
        self.surface = style.surface;
    }

    fn empty(&self) -> bool {
        self.text.trim().is_empty()
    }
}

/// The face in the text input, `create_imgui_font`. `None` until egui has read it.
fn input_font(ctx: &Context, path: &Path, index: u32) -> Option<FontFamily> {
    let name = format!("emboss {} {index}", path.display());
    let family = FontFamily::Name(name.as_str().into());
    if ctx.fonts(|f| f.families().contains(&family)) {
        return Some(family);
    }
    let asked = Id::new(&name);
    if ctx.data(|d| d.get_temp::<bool>(asked)).is_some() {
        return None;
    }
    ctx.data_mut(|d| d.insert_temp(asked, true));
    let bytes = std::fs::read(path).ok()?;
    ab_glyph::FontRef::try_from_slice_and_index(&bytes, index).ok()?;
    let mut data = FontData::from_owned(bytes);
    data.index = index;
    ctx.add_font(egui::epaint::text::FontInsert::new(
        &name,
        data,
        vec![egui::epaint::text::InsertFontFamily {
            family: family.clone(),
            priority: egui::epaint::text::FontPriority::Highest,
        }],
    ));
    ctx.request_repaint();
    None
}

/// The colour of a name: orange when its value is not the style's, or not the one it had.
pub(super) fn named(im: &mut Im<'_>, name: &str, modified: bool, offset: f32) -> Response {
    im.align();
    let ink = if modified { MODIFIED } else { im.ink };
    let r = im.coloured(name, ink);
    im.same_line(offset);
    r
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mark {
    Off,
    Usable,
    /// Teal without the pointer
    On,
}

/// What `StyleManager` knows about the letters of a text in a font.
#[derive(Clone, Copy)]
struct Written {
    /// Every letter has a glyph.
    known: bool,
    /// The height of a line and that of the letters, in the size of the font
    line: f32,
    letters: f32,
}

impl TextTool {
    fn written(&mut self) -> Written {
        let index = self.layout.properties.collection_number.unwrap_or(0);
        if let Some((font, i, text, written)) = &self.written
            && (font, *i, text) == (&self.font, index, &self.text)
        {
            return *written;
        }
        let bytes = std::fs::read(&self.font).unwrap_or_default();
        let written =
            ttf_parser::Face::parse(&bytes, index).map_or(Written { known: false, line: 1., letters: 1. }, |f| {
                let size = f32::from(f.units_per_em());
                let letters = f32::from(f.ascender()) - f32::from(f.descender());
                Written {
                    known: self.text.chars().all(|c| c.is_control() || f.glyph_index(c).is_some()),
                    line: (letters + f32::from(f.line_gap())) / size,
                    letters: letters / size,
                }
            });
        self.written = Some((self.font.clone(), index, self.text.clone(), written));
        written
    }

    /// `GLGizmoEmboss::calculate_scale`: how much taller and thicker the letters are in the world.
    fn scale(&self, scene: &scene::Scene) -> [f32; 2] {
        let Some((i, j)) = emboss::find(scene, self.volume) else { return [1.; 2] };
        let o = &scene.model.objects[i];
        let world = o.instances[0].transform.compose(emboss::placed(&o.volumes[j]));
        [1, 2].map(|k| emboss::axis(world, k).length() as f32).map(|s| if (s * s - 1.).abs() < 1e-4 { 1. } else { s })
    }
}

impl App {
    /// An icon that can be clicked and is teal under the pointer, or always when it is `on`.
    fn mark(&mut self, im: &mut Im<'_>, name: &str, state: Mark, tip: &str) -> bool {
        self.mark_in(im, name, ICON, state, tip)
    }
    pub(super) fn mark_in(&mut self, im: &mut Im<'_>, name: &str, size: f32, state: Mark, tip: &str) -> bool {
        let look = Look::of(im.ui);
        let usable = state != Mark::Off;
        let over = Rect::from_min_size(im.at + vec2(0., 5.), Vec2::splat(size));
        let over = usable && im.ui.is_enabled() && im.ui.rect_contains_pointer(over);
        let tint = match state {
            Mark::Off => look.soft.gamma_multiply(0.6),
            _ if state == Mark::On || over => TEAL,
            _ => im.ink,
        };
        let icon = self.icon(&format!("{name}:white")).map(|i| i.tint(tint));
        let r = im.symbol((name, "mark"), icon, size, usable);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, usable, tip));
        panel::tip(&r, im.ui.ctx().content_rect(), tip);
        r.clicked()
    }

    /// The arrow that takes a change back. Its place stays free while there is none.
    fn undo_mark(&mut self, im: &mut Im<'_>, changed: bool, tip: &str) -> bool {
        im.same_line(0.);
        if changed {
            let tip = self.tr(tip);
            return self.mark(im, "undo", Mark::On, &tip);
        }
        im.symbol("no undo", None, ICON, false);
        false
    }

    /// The panel of the text tool. `false` when it is to close.
    pub(super) fn text_panel(&mut self, ctx: &Context, tool: &mut TextTool) -> bool {
        self.emboss_fonts.fonts.load(&self.root, ctx);
        let Some(catalog) = self.emboss_fonts.fonts.catalog.take() else {
            return true;
        };
        let open = self.text_frame(ctx, tool, &catalog);
        self.emboss_fonts.fonts.catalog = Some(catalog);
        open
    }

    fn text_frame(&mut self, ctx: &Context, tool: &mut TextTool, catalog: &fonts::Catalog) -> bool {
        let mut styles = match self.emboss_fonts.styles.take() {
            Some(styles) => styles,
            None => {
                let (font, size) = crate::system_theme::font();
                Styles::read(&self.desktop.config.settings, catalog, (&font, size), &self.cat)
            }
        };
        let open = self.text_state(ctx, tool, catalog, &mut styles);
        self.emboss_fonts.styles = Some(styles);
        open
    }

    fn text_state(
        &mut self,
        ctx: &Context,
        tool: &mut TextTool,
        catalog: &fonts::Catalog,
        styles: &mut Styles,
    ) -> bool {
        if let Some(create) = tool.create.take() {
            if let Err(e) = self.create_text(tool, create, catalog, styles) {
                self.message = self.tr(&e);
                return false;
            }
        } else if !self.follow_selection(tool) {
            return false;
        }
        if tool.revision != self.editor.revision && !tool.load(&self.editor.scene, self.editor.revision) {
            return false;
        }
        if !tool.layout.resolved {
            tool.layout.resolve(catalog, &mut tool.font);
        }
        let Some((i, j)) = emboss::find(&self.editor.scene, tool.volume) else { return false };
        let o = &self.editor.scene.model.objects[i];
        let only = o.volumes.len() == 1 || !o.volumes.iter().enumerate().any(|(k, v)| k != j && v.is_model_part());
        let kind = o.volumes[j].kind;
        let canvas = ctx.content_rect();
        let anchor = self.tool_anchor(canvas);
        let stored =
            styles.items.iter().position(|s| Some(&s.config.name) == tool.layout.metadata.as_ref().map(|c| &c.name));
        let kept = stored.map(|k| styles.items[k].clone());
        let mut asked = Asked::default();
        let listed = Popup::is_any_open(ctx);
        let first = styles.items.first().map(|s| s.write());
        im::show_tall(ctx, "text_panel", (anchor, canvas), |im| {
            im.pad = vec2(4., 5.);
            let names = ["Font", "Height", "Depth"].map(|n| self.tr(n));
            let input = MARGIN.x + INDENT + im.widest(names.iter().map(String::as_str)) + 10.;
            let missing = tool.layout.missing;
            im.disabled(missing, |im| {
                self.text_input(im, tool, &mut asked);
                // `10 - 4`, as the icons at the ends of the rows make them higher
                im.space.y = 6.;
                self.style_row(im, tool, (catalog, styles), (stored, input), &mut asked);
            });
            im.space.y = 6.;
            self.font_row(im, tool, catalog, (kept.as_ref(), input), &mut asked);
            im.disabled(missing, |im| {
                self.height_and_depth(im, tool, (kept.as_ref(), input), &mut asked);
                im.nothing();
                if im.tree(&self.tr("Advanced")) && !missing {
                    self.advanced_rows(im, tool, kept.as_ref(), only, &mut asked);
                }
                im.nothing();
                if !only {
                    im.separator();
                    im.nothing();
                    self.operation_row(im, kind, &mut asked.kind);
                }
            });
            im.nothing();
            im.separator();
            im.nothing();
            im.pad = im::PAD;
            let drag = (self.tr("Drag"), self.tr("Position on surface"));
            im.help(self.icon("toolbar_tooltip"), &[drag]);
            im.same_line(0.);
            let changed = first.is_some_and(|f| f != tool.current().write());
            let reset = im.button(&self.tr("Reset"), changed && !missing);
            panel::tip(&reset, canvas, &self.tr("Reset all options except the text and operation"));
            if reset.clicked() {
                asked.style = Some(super::styles::Action::Load(0));
            }
            im.same_line(0.);
            let done = self.tr("Done");
            im.right_aligned([done.as_str()]);
            asked.done = im.button(&done, true).clicked();
        });
        // Escape closes a list or answers a question before it closes the panel.
        let asking = listed || self.emboss_fonts.prompt.is_some();
        if let Some(prompt) = self.style_question(ctx, styles) {
            asked.style = Some(prompt);
        }
        if let Some(action) = asked.style.take() {
            asked.rebuild |= self.style_action(tool, styles, action);
        }
        let escaped = !asking && ctx.input(|i| i.key_pressed(Key::Escape));
        if asked.face_camera {
            self.face_camera(tool.volume);
            tool.load(&self.editor.scene, self.editor.revision);
            asked.rebuild |= tool.surface;
        }
        if asked.rebuild || asked.place || asked.kind.is_some() {
            // A style may bring another font.
            if !tool.layout.resolved {
                tool.layout.resolve(catalog, &mut tool.font);
            }
            let follows = tool.surface || tool.layout.properties.per_glyph;
            let again = asked.rebuild || asked.kind.is_some() || follows;
            self.rebuild_text(tool, asked.kind.unwrap_or(kind), asked.slides, again);
        }
        if !tool.layout.properties.per_glyph && !tool.preview || only {
            tool.guides = None;
        } else if tool.guides.as_ref().is_none_or(|g| g.0 != self.editor.revision) {
            let config = tool.layout.config(&tool.font, &tool.text, tool.size);
            let rings = emboss::guides(&self.editor.scene, tool.volume, &tool.font, &config);
            tool.guides = Some((self.editor.revision, rings.unwrap_or_default()));
            self.view = None;
        }
        !(asked.done || escaped)
    }

    /// Follows the selection as `data_changed` does: another text takes the panel, anything else closes it.
    fn follow_selection(&mut self, tool: &mut TextTool) -> bool {
        let scene = &self.editor.scene;
        let Some((i, j)) = emboss::find(scene, tool.volume) else { return false };
        if scene.selected.len() != 1 || !scene.selected.contains(&i) {
            return false;
        }
        match scene.focus().and_then(|id| emboss::find(scene, id)) {
            Some((a, b)) if (a, b) != (i, j) => {
                let v = &scene.model.objects[a].volumes[b];
                if v.text_configuration.is_none() {
                    // A click on an instance is no other part.
                    return false;
                }
                tool.volume = v.id;
                tool.revision = 0;
                tool.load(scene, self.editor.revision)
            }
            _ => true,
        }
    }

    pub(super) fn create_text(
        &mut self,
        tool: &mut TextTool,
        create: Create,
        catalog: &fonts::Catalog,
        styles: &Styles,
    ) -> Result<(), String> {
        let style = styles.items.get(styles.active).ok_or("No active font in style. Select correct one.")?.clone();
        tool.take(&style);
        tool.font = self.root.join("fonts/HarmonyOS_Sans_SC_Regular.ttf");
        tool.layout.resolve(catalog, &mut tool.font);
        tool.text = self.tr(emboss::DEFAULT_TEXT);
        // The translation may need letters that the font does not have.
        if !can_write(&tool.font, tool.layout.properties.collection_number, &tool.text) {
            tool.text = emboss::DEFAULT_TEXT.into();
        }
        tool.surface &= create.object.is_some();
        let settings = tool.settings();
        let mut id = None;
        let position = emboss_position(&self.editor.scene, self.camera.middle());
        let at = create.at.or_else(|| self.facing(create.object?));
        self.editor.edit(|s| {
            let made = match create.object {
                Some(i) => emboss::add_part(s, i, create.kind, at, &settings)?,
                None => emboss::add_object(s, position, &settings)?,
            };
            let (i, j) = emboss::find(s, made).ok_or("No editable volume")?;
            s.selected = [i].into();
            s.focus = (s.model.objects[i].volumes.len() > 1).then_some(made);
            let o = &mut s.model.objects[i];
            let copy = at.map_or(0, |at| at.instance);
            if let Some(angle) = style.angle.filter(|_| at.is_some() || create.object.is_none()) {
                emboss::turn(&mut o.volumes[j].transform, o.instances[copy].transform, -angle.to_degrees());
            }
            id = Some(made);
            Ok(())
        })?;
        tool.volume = id.ok_or("No editable volume")?;
        tool.load(&self.editor.scene, self.editor.revision);
        self.view = None;
        Ok(())
    }

    /// Makes the volume again, `process`. An empty text stays as it was.
    fn rebuild_text(&mut self, tool: &mut TextTool, kind: Kind, slides: bool, again: bool) {
        if tool.empty() {
            return;
        }
        let (id, settings) = (tool.volume, tool.settings());
        let (turned, above) = (tool.angle, tool.distance.unwrap_or(0.));
        // Letters that follow the surface are raised instead of the volume.
        let from = if tool.layout.properties.per_glyph { above } else { tool.lifted };
        let result =
            self.editor.stroke(slides, |s| emboss::remake(s, id, kind, &settings, turned, [from, above], again));
        match result {
            Ok(()) => {
                tool.revision = self.editor.revision;
                tool.lifted = above;
                self.view = None;
            }
            Err(e) => {
                self.message = self.tr(&e);
                tool.revision = 0;
                tool.load(&self.editor.scene, self.editor.revision);
            }
        }
    }

    /// Turns the volume to look at the camera, about its own origin.
    pub(super) fn face_camera(&mut self, id: ObjectId) {
        let eye = self.camera.rotation().transpose().transform_vector3(glam::Vec3::Z).as_dvec3();
        let up = self.camera.rotation().transpose().transform_vector3(glam::Vec3::Y).as_dvec3();
        let upright = !self.emboss_fonts.free;
        let result = self.editor.edit(|s| {
            let (i, j) = emboss::find(s, id).ok_or("No editable volume")?;
            let o = &mut s.model.objects[i];
            let instance = o.instances[0].transform;
            let world = instance.compose(emboss::placed(&o.volumes[j]));
            let origin = glam::DVec3::from(world.offset());
            let mut new = emboss::frame(origin, eye);
            if !upright {
                let z = eye.normalize();
                let y = (up - z * up.dot(z)).normalize();
                let m = glam::DMat3::from_cols(y.cross(z), y, z).transpose().to_cols_array_2d();
                new = orca_geometry::Transformation::from_linear(m);
                new.set_offset(origin.to_array());
            }
            // It keeps its size, its mirroring and, while the lock is closed, its turn.
            let mut size = [0, 1, 2].map(|k| emboss::axis(world, k).length());
            if emboss::mirrored(world) {
                size[0] = -size[0];
            }
            let mut volume = instance.inverse().compose(new).compose(emboss::scaling(size));
            if upright {
                emboss::turn(&mut volume, instance, emboss::angle(world));
            }
            emboss::place(&mut o.volumes[j], volume);
            Ok(())
        });
        if let Err(e) = result {
            self.message = e;
        }
        self.view = None;
    }

    fn text_input(&mut self, im: &mut Im<'_>, tool: &mut TextTool, asked: &mut Asked) {
        let before = tool.text.clone();
        let [scale, _] = tool.scale(&self.editor.scene);
        let written = tool.written();
        // `StyleManager::get_imgui_font_size` is the height of a line, which ImGui makes the height of the letters.
        let high = written.line * tool.size * scale / 0.3528;
        let index = tool.layout.properties.collection_number.unwrap_or(0);
        let known = input_font(im.ui.ctx(), &tool.font, index);
        let font = FontId::new(high.clamp(18., 60.) / written.letters, known.unwrap_or(FontFamily::Proportional));
        let mut warnings = vec![];
        let mut warn = |text: &str| warnings.push(self.tr(text));
        if tool.empty() {
            warn("Embossed text cannot contain only white spaces.");
        }
        if !written.known {
            warn("Text contains character glyph (represented by '?') unknown by font.");
        }
        let properties = &tool.layout.properties;
        if properties.skew.is_some() {
            warn("Text input doesn't show font skew.");
        }
        if properties.boldness.is_some() {
            warn("Text input doesn't show font boldness.");
        }
        if properties.line_gap.is_some() {
            warn("Text input doesn't show gap between lines.");
        }
        if high > 60. {
            warn("Too tall, diminished font height inside text input.");
        }
        if high < 18. {
            warn("Too small, enlarged font height inside text input.");
        }
        if tool.text.trim_end().contains('\n') && matches!(properties.align.0, H::Center | H::Right) {
            warn("Text doesn't show current horizontal alignment.");
        }
        let place = im.dummy(vec2(im.available(), 3. * (im::FONT + im.space.y)));
        let ink = im.ink;
        let mut ui = im.ui.new_child(UiBuilder::new().max_rect(place.shrink2(im.pad)));
        fonts::slim(&mut ui);
        let response = ScrollArea::both().id_salt("emboss text").auto_shrink([false; 2]).show(&mut ui, |ui| {
            // Lines are not broken.
            let mut layout = |ui: &Ui, text: &dyn egui::TextBuffer, _: f32| {
                let job = egui::text::LayoutJob::simple(text.as_str().into(), font.clone(), ink, f32::INFINITY);
                ui.fonts_mut(|f| f.layout_job(job))
            };
            let edit = egui::TextEdit::multiline(&mut tool.text).frame(false).margin(Margin::ZERO).desired_rows(1);
            ui.add_sized(ui.available_size(), edit.desired_width(f32::INFINITY).layouter(&mut layout))
        });
        let response = response.inner;
        if response.gained_focus() {
            crate::controls::select_all(im.ui, &response, &tool.text);
        }
        let line = Color32::from_rgba_unmultiplied(110, 110, 128, 128);
        im.ui.painter().rect_stroke(place, 2., Stroke::new(1., line), StrokeKind::Inside);
        // An undo in the field can report a change that is none.
        asked.rebuild |= response.changed() && tool.text != before;
        if !warnings.is_empty() {
            let at = pos2(place.right() - ICON - 8., place.bottom() - ICON - 8.);
            if let Some(image) = self.icon("obj_warning") {
                image.paint_at(im.ui, Rect::from_min_size(at, Vec2::splat(ICON)));
            }
            panel::tip(&response, im.ui.ctx().content_rect(), &warnings.join("\n"));
        }
    }

    fn style_row(
        &mut self,
        im: &mut Im<'_>,
        tool: &mut TextTool,
        (catalog, styles): (&fonts::Catalog, &mut Styles),
        (stored, input): (Option<usize>, f32),
        asked: &mut Asked,
    ) {
        use super::styles::Action;
        let current = tool.current();
        let name = tool.layout.metadata.as_ref().map_or_else(String::new, |c| c.name.clone());
        let modified = stored.is_some_and(|i| current.write() != styles.items[i].write());
        im.align();
        let ink = if stored.is_none() { TEAL } else { im.ink };
        im.coloured(&self.tr("Style"), ink);
        im.same_line(input);
        let shown = fonts::truncated(im.ui, &name, im.width("Maximal style name..")) + if modified { "*" } else { "" };
        let picker = &mut tool.layout.picker;
        let (r, picked) = picker.styles(im, catalog, styles, (stored, &shown), &tool.text);
        let hint = if modified { "Modified style \"%1%\"" } else { "Current style is \"%1%\"" };
        panel::tip(&r, im.ui.ctx().content_rect(), &self.tr(hint).replace("%1%", &name));
        match picked {
            Some(Action::Load(i)) if modified => self.emboss_fonts.prompt = Some(Prompt::Load(i)),
            picked => asked.style = picked,
        }
        let usable = |on| if on { Mark::Usable } else { Mark::Off };
        im.same_line(0.);
        let tip = if stored.is_some() { "Rename current style." } else { "Can't rename temporary style." };
        let tip = self.tr(tip);
        if self.mark(im, "edit_button", usable(stored.is_some()), &tip)
            && let Some(i) = stored
        {
            self.emboss_fonts.prompt = Some(Prompt::Rename(i, name.clone()));
        }
        im.same_line(0.);
        let tip = match stored {
            None => self.tr("First Add style to list."),
            Some(_) if modified => self.tr("Save %1% style").replace("%1%", &name),
            Some(_) => self.tr("No changes to save."),
        };
        if self.mark(im, "save", usable(modified), &tip)
            && let Some(i) = stored
        {
            asked.style = Some(Action::Save(i));
        }
        im.same_line(0.);
        let valid = current.config.source == fonts::SOURCE;
        let tip = match (valid, stored) {
            (false, None) => self.tr("Only valid font can be added to style."),
            (_, None) => self.tr("Add style to my list."),
            _ => self.tr("Save as new style."),
        };
        if self.mark(im, "add_copies", usable(valid || stored.is_some()), &tip) {
            match stored {
                None => asked.style = Some(Action::Add(styles.unique_name(&name))),
                Some(_) => self.emboss_fonts.prompt = Some(Prompt::Add(styles.unique_name(&name))),
            }
        }
        im.same_line(0.);
        let can = stored.is_some() && styles.items.len() > 1;
        let tip = if can {
            self.tr("Delete \"%1%\" style.")
        } else if styles.items.len() == 1 {
            self.tr("Can't delete \"%1%\". It is last style.")
        } else {
            self.tr("Can't delete temporary style \"%1%\".")
        };
        if self.mark(im, "delete", usable(can), &tip.replace("%1%", &name))
            && let Some(i) = stored
        {
            self.emboss_fonts.prompt = Some(Prompt::Delete(i));
        }
    }

    fn font_row(
        &mut self,
        im: &mut Im<'_>,
        tool: &mut TextTool,
        catalog: &fonts::Catalog,
        (stored, input): (Option<&Style>, f32),
        asked: &mut Asked,
    ) {
        let changed = stored.is_some_and(|s| {
            let p = &s.config.properties;
            let now = &tool.layout.properties;
            p.face_name != now.face_name || p.boldness != now.boldness || p.skew != now.skew
        });
        named(im, &self.tr("Font"), changed || stored.is_none(), input);
        let name = tool.layout.face.as_ref().map_or_else(
            || tool.font.file_name().and_then(|v| v.to_str()).unwrap_or(" --- ").to_owned(),
            |face| face.name.clone(),
        );
        // The original's magnifier has the same number as this arrow, which is what it shows.
        let icons = ["confirm_dark:white", "im_text_search_close:white"].map(|name| self.icon(name));
        let layout = &mut tool.layout;
        if let Some(face) = layout.picker.fonts(im, (&self.cat, icons), catalog, &name, &tool.text) {
            if face.letters() {
                layout.select(face, &mut tool.font, false);
                asked.rebuild = true;
            } else {
                let text = self.tr("Font \"%1%\" can't be selected.").replace("%1%", &face.name);
                let title = self.tr("%s info").replace("%s", "Orca Slicer");
                self.settings.errors.push_back(crate::typed::Message { title, text, logo: "exclamation" });
            }
        }
        im.same_line(0.);
        if layout.missing {
            if im.button(&self.tr("Apply"), layout.face.is_some()).clicked()
                && let Some(face) = layout.face.clone()
            {
                layout.select(face, &mut tool.font, false);
                asked.rebuild = true;
            }
        } else {
            let face = layout.face.clone();
            let state = |on| match (face.is_some(), on) {
                (false, _) => Mark::Off,
                (_, true) => Mark::On,
                _ => Mark::Usable,
            };
            let italic = face.as_ref().is_some_and(fonts::Face::italic) || layout.properties.skew.is_some();
            let tip = self.tr(if italic { "Unset italic" } else { "Set italic" });
            let icon = if italic { "make_unitalic" } else { "make_italic" };
            if self.mark(im, icon, state(italic), &tip) {
                layout.set_italic(!italic, catalog, &mut tool.font);
                asked.rebuild = true;
            }
            im.same_line(0.);
            let bold = face.as_ref().is_some_and(|f| f.weight >= 600) || layout.properties.boldness.is_some();
            let tip = self.tr(if bold { "Unset bold" } else { "Set bold" });
            let icon = if bold { "make_unbold" } else { "make_bold" };
            if self.mark(im, icon, state(bold), &tip) {
                layout.set_bold(!bold, catalog, &mut tool.font);
                asked.rebuild = true;
            }
        }
        if self.undo_mark(im, changed, "Revert font changes.")
            && let Some(style) = stored
        {
            let (boldness, skew) = (style.config.properties.boldness, style.config.properties.skew);
            let mut config = style.config.clone();
            config.text.clone_from(&tool.text);
            config.size_in_mm = tool.size;
            layout.load(&config);
            layout.resolve(catalog, &mut tool.font);
            layout.properties.boldness = boldness;
            layout.properties.skew = skew;
            asked.rebuild = true;
        }
    }

    fn height_and_depth(
        &mut self,
        im: &mut Im<'_>,
        tool: &mut TextTool,
        (stored, input): (Option<&Style>, f32),
        asked: &mut Asked,
    ) {
        let inches = self.desktop.flag("use_inches");
        let per = if inches { MM_PER_INCH } else { 1. };
        let unit = if inches { " in" } else { " mm" };
        let scale = tool.scale(&self.editor.scene);
        let wide = 12. * im.width("M");
        // What the style says is not scaled, and neither is the value that a click on the arrow gives.
        let rows = [
            ("Height", tool.size, stored.map(|s| s.config.size_in_mm), "Revert text size."),
            ("Depth", tool.depth as f32, stored.map(|s| s.depth as f32), "Revert embossed depth."),
        ];
        for (k, (label, value, kept, undo)) in rows.into_iter().enumerate() {
            let shown = value * scale[k] / per;
            let changed = kept.is_some_and(|d| (d / per - shown).abs() > 1e-4);
            named(im, &self.tr(label), changed || kept.is_none(), input);
            let format = Format { decimals: 1 + k + usize::from(inches), unit, centred: false };
            let mut next = im.stepped(label, f64::from(shown), wide, format, [0.1, 1.]).map(|v| v as f32 * per);
            if self.undo_mark(im, changed, undo) {
                next = kept;
            }
            let Some(next) = next.map(|v| v / scale[k]) else { continue };
            if k == 0 {
                tool.size = next.clamp(0.1, 1000.);
            } else {
                tool.depth = f64::from(next).clamp(0.01, 1e4);
            }
            asked.rebuild = true;
        }
    }

    fn advanced_rows(
        &mut self,
        im: &mut Im<'_>,
        tool: &mut TextTool,
        stored: Option<&Style>,
        only: bool,
        asked: &mut Asked,
    ) {
        let names =
            ["Use surface", "Per glyph", "Alignment", "Char gap", "Line gap", "Boldness", "Skew ratio", "From surface"];
        let names: Vec<String> = names.iter().chain(&["Keep up", "Collection"]).map(|n| self.tr(n)).collect();
        let widest = im.widest(names.iter().map(String::as_str)).max(im.width(&self.tr("Rotation")) + ICON + 20.);
        let offset = widest + 30. + INDENT;
        im.indent += INDENT;
        im.at.x += INDENT;
        im.nothing();
        self.surface_rows(im, tool, (stored, offset), only, asked);
        self.align_row(im, tool, (stored, offset), asked);
        self.sliders(im, tool, (stored, offset), asked);
        self.placement_rows(im, tool, (stored, offset), only, asked);
        im.indent -= INDENT;
        im.at.x -= INDENT;
    }

    fn surface_rows(
        &mut self,
        im: &mut Im<'_>,
        tool: &mut TextTool,
        (stored, offset): (Option<&Style>, f32),
        only: bool,
        asked: &mut Asked,
    ) {
        let changed = stored.is_some_and(|s| s.surface != tool.surface);
        im.disabled(!tool.surface && only, |im| {
            named(im, &self.tr("Use surface"), changed || stored.is_none(), offset);
            if im.check("", &mut tool.surface).changed() {
                if tool.surface {
                    tool.distance = None;
                }
                asked.rebuild = true;
            }
            if self.undo_mark(im, changed, "Revert using of model surface.")
                && let Some(s) = stored
            {
                tool.surface = s.surface;
                asked.rebuild = true;
            }
        });
        let kept = stored.map(|s| s.config.properties.per_glyph);
        let now = tool.layout.properties.per_glyph;
        let changed = kept.is_some_and(|k| k != now);
        im.disabled(!now && only, |im| {
            named(im, &self.tr("Per glyph"), changed || stored.is_none(), offset);
            let mut on = now;
            let r = im.check("", &mut on);
            if self.undo_mark(im, changed, "Revert Transformation per glyph.") {
                on = !now;
            }
            let tip = self.tr(if now {
                "Set global orientation for whole text."
            } else {
                "Set position and orientation per glyph."
            });
            panel::tip(&r, im.ui.ctx().content_rect(), &tip);
            tool.preview = r.hovered();
            asked.rebuild |= on != now;
            tool.layout.properties.per_glyph = on;
        });
    }

    fn align_row(
        &mut self,
        im: &mut Im<'_>,
        tool: &mut TextTool,
        (stored, offset): (Option<&Style>, f32),
        asked: &mut Asked,
    ) {
        let def = stored.map(|s| s.config.properties.align);
        let changed = def.is_some_and(|a| a != tool.layout.properties.align);
        named(im, &self.tr("Alignment"), changed || stored.is_none(), offset);
        let align = &mut tool.layout.properties.align;
        let before = *align;
        let mut pick = |im: &mut Im<'_>, icon, label, on| {
            let tip = if on { String::new() } else { self.cat.context("Alignment", label).to_owned() };
            self.mark(im, icon, if on { Mark::On } else { Mark::Usable }, &tip) && !on
        };
        for (value, icon, label) in [
            (H::Left, "align_horizontal_left", "Left"),
            (H::Center, "align_horizontal_center", "Center"),
            (H::Right, "align_horizontal_right", "Right"),
        ] {
            if pick(im, icon, label, before.0 == value) {
                align.0 = value;
            }
            im.same_line(0.);
        }
        im.same_line_after(20.);
        for (k, (value, icon, label)) in [
            (V::Top, "align_vertical_top", "Top"),
            (V::Center, "align_vertical_center", "Middle"),
            (V::Bottom, "align_vertical_bottom", "Bottom"),
        ]
        .into_iter()
        .enumerate()
        {
            if k > 0 {
                im.same_line(0.);
            }
            if pick(im, icon, label, before.1 == value) {
                align.1 = value;
            }
        }
        if self.undo_mark(im, changed, "Revert alignment.")
            && let Some(a) = def
        {
            *align = a;
        }
        asked.rebuild |= *align != before;
    }

    /// Character gap, line gap, boldness and skew. Zero is stored as no value.
    fn sliders(
        &mut self,
        im: &mut Im<'_>,
        tool: &mut TextTool,
        (stored, offset): (Option<&Style>, f32),
        asked: &mut Asked,
    ) {
        let index = tool.layout.properties.collection_number.unwrap_or(0);
        if tool.layout.spacing.is_none_or(|(cached, _)| cached != index) {
            tool.layout.read_font(&tool.font);
        }
        let half = tool.layout.spacing.map_or(0, |(_, limit)| limit) as f32;
        let multiline = tool.text.trim_end().contains('\n');
        let read = |p: &orca_model::FontProperties| {
            let [char, line] = [p.char_gap, p.line_gap].map(|v| v.map_or(0., |v| v as f32));
            [char, line, p.boldness.unwrap_or(0.), p.skew.unwrap_or(0.)]
        };
        let mut values = read(&tool.layout.properties);
        let defaults = stored.map(|s| read(&s.config.properties));
        let points = format!(" {}", self.tr("points"));
        let wide = 12. * im.width("M");
        // The sliders end at half the ascent or at 1, but more can be typed.
        let rows = [
            ("Char gap", "Distance between characters", "Revert gap between characters", half, 20000.),
            ("Line gap", "Distance between lines", "Revert gap between lines", half, 20000.),
            ("Boldness", "Tiny / Wide glyphs", "Undo boldness", half, 5e5),
            ("Skew ratio", "Italic strength ratio", "Undo letter's skew", 1., 100.),
        ];
        for (k, (label, hint, undo, limit, most)) in rows.into_iter().enumerate() {
            let changed = defaults.is_some_and(|d| (d[k] - values[k]).abs() > 1e-4);
            im.disabled(k == 1 && !multiline, |im| {
                named(im, &self.tr(label), changed || stored.is_none(), offset);
                let format = if k == 3 { ("", 2) } else { (points.as_str(), 0) };
                let format = Format { decimals: format.1, unit: format.0, centred: true };
                let edit = (self.icon("edit_button:white"), &*self.tr("Edit"));
                let slide = im.grab(label, &mut values[k], -limit..=limit, wide, (format, None), edit);
                panel::tip(&slide.r, im.ui.ctx().content_rect(), &self.tr(hint));
                asked.slides |= slide.changed && !slide.stopped;
                asked.rebuild |= slide.changed;
                if self.undo_mark(im, changed, undo)
                    && let Some(d) = defaults
                {
                    values[k] = d[k];
                    asked.rebuild = true;
                }
                values[k] = values[k].clamp(-most, most);
            });
        }
        let p = &mut tool.layout.properties;
        let whole = |v: f32| (v.abs() >= 0.9).then_some(v.round() as i32);
        p.char_gap = whole(values[0]);
        p.line_gap = whole(values[1]);
        p.boldness = (values[2] != 0.).then_some(values[2]);
        p.skew = (values[3] != 0.).then_some(values[3]);
    }

    /// From surface, rotation, the collection and the button that turns the text to the camera.
    fn placement_rows(
        &mut self,
        im: &mut Im<'_>,
        tool: &mut TextTool,
        (stored, offset): (Option<&Style>, f32),
        only: bool,
        asked: &mut Asked,
    ) {
        let inches = self.desktop.flag("use_inches");
        let per = if inches { MM_PER_INCH } else { 1. };
        let wide = 12. * im.width("M");
        let canvas = im.ui.ctx().content_rect();
        let icon = self.icon("edit_button:white");
        let edit = || (icon.clone(), self.tr("Edit"));
        let def = stored.map(|s| s.distance.unwrap_or(0.));
        let mut value = tool.distance.unwrap_or(0.) / per;
        let changed = def.is_some_and(|d| (d - value * per).abs() > 1e-4);
        let (icon, tip) = edit();
        im.disabled(tool.surface || only, |im| {
            named(im, &self.tr("From surface"), changed || stored.is_none(), offset);
            let limit = 2. * tool.depth as f32 / per;
            let (decimals, unit) = if inches { (3, " in") } else { (2, " mm") };
            let format = (Format { decimals, unit, centred: true }, None);
            let slide = im.grab("From surface", &mut value, -limit..=limit, wide, format, (icon, &tip));
            panel::tip(&slide.r, canvas, &self.tr("Distance of the center of the text to the model surface."));
            if slide.changed {
                asked.slides = !slide.stopped;
                tool.distance = (value != 0.).then_some(value * per);
                asked.place = true;
            }
            if self.undo_mark(im, changed, "Undo translation")
                && let Some(d) = def
            {
                tool.distance = (d != 0.).then_some(d);
                asked.place = true;
            }
        });
        let def = stored.map(|s| -s.angle.unwrap_or(0.).to_degrees());
        let changed = def.is_some_and(|d| (d - tool.angle).abs() > 1e-3);
        named(im, &self.tr("Rotation"), changed || stored.is_none(), offset);
        let format = (Format { decimals: 2, unit: " °", centred: true }, None);
        let mut value = tool.angle;
        let edit = (self.icon("edit_button:white"), &*tip);
        let slide = im.grab("Rotation", &mut value, -180.0..=180.0, wide, format, edit);
        panel::tip(&slide.r, canvas, &self.tr("Rotate text Clockwise."));
        if slide.changed {
            asked.slides = !slide.stopped;
            tool.angle = value;
            asked.place = true;
        }
        if self.undo_mark(im, changed, "Undo rotation")
            && let Some(d) = def
        {
            tool.angle = d;
            asked.place = true;
        }
        if !only {
            im.same_line(offset - ICON - 10.);
            let upright = !self.emboss_fonts.free;
            let tip = self.tr(if upright {
                "Unlock the text's rotation when moving text along the object's surface."
            } else {
                "Lock the text's rotation when moving text along the object's surface."
            });
            let icon = if upright { "lock_closed" } else { "lock_open" };
            if self.mark(im, icon, Mark::Usable, &tip) {
                self.emboss_fonts.free = upright;
            }
        }
        if tool.layout.collection_count > 1 {
            let index = tool.layout.properties.collection_number.unwrap_or(0);
            named(im, &self.tr("Collection"), false, offset);
            let rows: Vec<String> = (0..tool.layout.collection_count).map(|i| i.to_string()).collect();
            if let Some(next) =
                im.combo("font collection", wide, &rows, index as usize).filter(|n| *n != index as usize)
            {
                tool.layout.properties.collection_number = (next != 0).then_some(next as u32);
                asked.rebuild = true;
            }
        }
        let r = im.button(&self.tr("Set text to face camera"), true);
        panel::tip(&r, canvas, &self.tr("Orient the text towards the camera."));
        asked.face_camera = r.clicked();
    }

    /// `draw_model_type`
    pub(super) fn operation_row(&mut self, im: &mut Im<'_>, kind: Kind, asked: &mut Option<Kind>) {
        im.text(&self.tr("Operation"));
        let mut rows = vec![
            (Kind::ModelPart, self.tr("Join"), "Click to change text into object part."),
            (
                Kind::NegativeVolume,
                self.cat.context("EmbossOperation", "Cut").to_owned(),
                "Click to change part type into negative volume.",
            ),
        ];
        if self.desktop.effective_mode() != orca_config::defs::Mode::Simple {
            rows.push((Kind::ParameterModifier, self.tr("Modifier"), "Click to change part type into modifier."));
        }
        for (k, label, tip) in rows {
            im.same_line(0.);
            let r = im.radio(&label, k == kind);
            if k != kind || k == Kind::ModelPart {
                panel::tip(&r, im.ui.ctx().content_rect(), &self.tr(tip));
            }
            if r.clicked() && k != kind {
                *asked = Some(k);
            }
        }
    }

    /// The popups of the style row. What was answered.
    fn style_question(&mut self, ctx: &Context, styles: &Styles) -> Option<super::styles::Action> {
        use super::styles::Action;
        let mut prompt = self.emboss_fonts.prompt.take()?;
        if let Prompt::Delete(i) = prompt
            && styles.items.len() <= i
        {
            return None;
        }
        let mut action = None;
        let mut closed = false;
        let title = self.tr(match &prompt {
            Prompt::Rename(..) => "Rename style",
            Prompt::Add(_) => "Save as new style",
            Prompt::Delete(_) => "Remove style",
            Prompt::Load(_) => "Warning",
        });
        let modal = Modal::new(Id::new("emboss style question")).show(ctx, |ui| {
            crate::controls::title(ui, title);
            match &mut prompt {
                Prompt::Rename(i, name) => {
                    let old = &styles.items[*i].config.name;
                    ui.label(self.tr("Rename style (%1%) for embossing text").replace("%1%", old) + ": ");
                    let (ok, cancel) = self.name_input(ui, styles, name, Some(*i));
                    if ok {
                        action = Some(Action::Rename(*i, name.clone()));
                    }
                    closed = cancel;
                }
                Prompt::Add(name) => {
                    ui.label(self.tr("New name of style") + ": ");
                    let (ok, cancel) = self.name_input(ui, styles, name, None);
                    if ok {
                        action = Some(Action::Add(name.clone()));
                    }
                    closed = cancel;
                }
                Prompt::Delete(i) | Prompt::Load(i) => {
                    let i = *i;
                    let delete = matches!(prompt, Prompt::Delete(_));
                    let question = if delete {
                        "Are you sure you want to permanently remove the \"%1%\" style?"
                    } else {
                        "Changing style to \"%1%\" will discard current style modification.\n\nWould you like to continue anyway?"
                    };
                    ui.label(self.tr(question).replace("%1%", &styles.items[i].config.name));
                    crate::controls::answers(ui, |ui| {
                        closed = crate::controls::other(ui, true, self.tr("No")).clicked();
                        if crate::controls::main(ui, true, self.tr("Yes")).clicked() {
                            action = Some(if delete { Action::Delete(i) } else { Action::Load(i) });
                        }
                    });
                }
            }
        });
        if action.is_none() && !closed && !modal.should_close() {
            self.emboss_fonts.prompt = Some(prompt);
        }
        action
    }

    /// The field of a new name. Whether it was confirmed, and whether it was given up.
    fn name_input(&mut self, ui: &mut Ui, styles: &Styles, name: &mut String, except: Option<usize>) -> (bool, bool) {
        let problem = super::styles::name_problem(styles, name, except);
        let ink = Color32::from_rgb(224, 125, 0);
        match problem {
            Some(text) => ui.colored_label(ink, self.tr(text)),
            None => ui.label(""),
        };
        let response = ui.text_edit_singleline(name);
        if ui.memory(|m| m.focused().is_none()) {
            response.request_focus();
        }
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let mut answer = (problem.is_none() && entered, false);
        crate::controls::answers(ui, |ui| {
            answer.1 = crate::controls::other(ui, true, self.tr("Cancel")).clicked();
            answer.0 |= crate::controls::main(ui, problem.is_none(), self.tr("OK")).clicked();
        });
        answer
    }

    /// Does what the style row asked for and stores the list. Whether the text is to be made again.
    fn style_action(&mut self, tool: &mut TextTool, styles: &mut Styles, action: super::styles::Action) -> bool {
        use super::styles::Action;
        let current = tool.current();
        let mut updated = styles.clone();
        let mut load = false;
        let mut renamed = None;
        let order = matches!(action, Action::Order);
        match action {
            Action::Load(j) if j < updated.items.len() => {
                updated.active = j;
                load = true;
            }
            Action::Load(_) => return false,
            Action::Order => {}
            Action::Save(j) => {
                updated.items[j] = current;
                updated.active = j;
            }
            Action::Add(name) => {
                let mut style = current;
                style.config.name = name;
                updated.active = updated.items.len();
                updated.items.push(style);
            }
            Action::Rename(j, name) => {
                let old = std::mem::replace(&mut updated.items[j].config.name, name.clone());
                renamed = Some((old, name));
                updated.active = j;
            }
            Action::Delete(j) => {
                updated.items.remove(j);
                updated.active = j.saturating_sub(1);
                load = true;
            }
        }
        if let Err(error) = self.desktop.save_with(|cfg| {
            updated.write(&mut cfg.settings);
            Ok(())
        }) {
            self.message = error.to_string();
            return false;
        }
        if order {
            return false;
        }
        *styles = updated;
        let style = styles.items[styles.active].clone();
        if load {
            tool.take(&style);
            tool.angle = -style.angle.unwrap_or(0.).to_degrees();
            tool.distance = style.distance;
            return true;
        }
        if let Some(config) = &mut tool.layout.metadata {
            config.name.clone_from(&style.config.name);
        }
        if let Some((old, new)) = renamed.filter(|(old, new)| old != new) {
            let id = tool.volume;
            if let Err(error) = self.editor.edit(|scene| {
                for part in scene.model.objects.iter_mut().flat_map(|object| &mut object.volumes) {
                    if let Some(config) = &mut part.text_configuration
                        && (config.name == old || part.id == id)
                    {
                        config.name.clone_from(&new);
                    }
                }
                Ok(())
            }) {
                self.message = error;
            }
            tool.revision = self.editor.revision;
        }
        false
    }
}

fn can_write(font: &Path, index: Option<u32>, text: &str) -> bool {
    let Ok(bytes) = std::fs::read(font) else { return false };
    ttf_parser::Face::parse(&bytes, index.unwrap_or(0))
        .is_ok_and(|face| text.chars().all(|c| c.is_control() || face.glyph_index(c).is_some()))
}
