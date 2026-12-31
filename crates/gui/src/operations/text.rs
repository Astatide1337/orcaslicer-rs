//! `GLGizmoEmboss::draw_window`: the Text panel. Each change makes the volume again.
use super::styles::{Prompt, Style, Styles};
use super::*;
use crate::controls::{Checkbox, Modal, Tip, radio_value, row, row_value};
use crate::look::{Look, TEAL};
use crate::panel;
use orca_model::{HorizontalAlign as H, ModelVolumeType as Kind, ObjectId, VerticalAlign as V};

/// `ImGuiWrapper::COL_MODIFIED`
const MODIFIED: Color32 = Color32::from_rgb(253, 111, 40);
/// `input_offset` and `advanced_input_offset`, from the left edge of the panel.
const INPUT: f32 = 78.;
const ADVANCED: f32 = 129.;
const INDENT: f32 = 20.;
const MM_PER_INCH: f32 = 25.4;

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
    advanced: bool,
    /// The slider whose number is being typed.
    typing: Option<&'static str>,
    revision: u64,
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
            advanced: false,
            typing: None,
            revision: 0,
        }
    }
}

/// What the panel asks for in a frame.
#[derive(Default)]
struct Asked {
    rebuild: bool,
    /// The change comes from a slider that is being dragged.
    slides: bool,
    kind: Option<Kind>,
    style: Option<super::styles::Action>,
    face_camera: bool,
    done: bool,
}

impl TextTool {
    pub(super) fn settings(&self) -> emboss::Settings {
        let mut config = self.layout.config(&self.font, &self.text, self.size);
        if config.name.is_empty() {
            config.name = "font_name".into();
        }
        let source = emboss::Source::Text { config, font: self.font.clone() };
        emboss::Settings { source, depth: self.depth, surface: self.surface }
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

/// A name at the left of a row, orange when its value is not the style's.
pub(super) fn named(ui: &mut Ui, width: f32, name: &str, modified: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(width - ui.spacing().item_spacing.x, 28.), Sense::hover());
    let look = Look::of(ui);
    let ink = match (ui.is_enabled(), modified) {
        (false, _) => look.soft,
        (_, true) => MODIFIED,
        _ => look.text,
    };
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(panel::TEXT), ink);
}

/// A slider of an advanced row: the value in the middle of a box, or a field to type it. Whether the pointer holds it.
pub(super) fn bar(
    ui: &mut Ui,
    id: &'static str,
    typing: &mut Option<&'static str>,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    text: &str,
) -> bool {
    let size = vec2(168., 28.);
    let (low, high) = (*range.start(), *range.end());
    if *typing == Some(id) {
        let r = ui.add_sized(size, DragValue::new(value).speed(0.).range(range).update_while_editing(false));
        if r.lost_focus() {
            *typing = None;
        }
        return false;
    }
    let (rect, r) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let held = r.interact_pointer_pos().is_some() || r.drag_stopped();
    if let Some(at) = r.interact_pointer_pos() {
        let now = low + ((at.x - rect.left()) / rect.width()).clamp(0., 1.) * (high - low);
        *value = now;
        ui.data_mut(|d| d.insert_temp(r.id, now));
    } else if r.drag_stopped() {
        *value = ui.data(|d| d.get_temp(r.id)).unwrap_or(*value);
    }
    let look = Look::of(ui);
    ui.painter().rect_stroke(rect, 2., Stroke::new(1., look.line), StrokeKind::Inside);
    let at = ((*value - low) / (high - low).max(f32::EPSILON)).clamp(0., 1.);
    let x = rect.left() + 4. + at * (rect.width() - 8.);
    let handle = Rect::from_center_size(pos2(x, rect.center().y), vec2(8., rect.height() - 4.));
    ui.painter().rect_filled(handle, 2., TEAL.gamma_multiply(if ui.is_enabled() { 0.6 } else { 0.3 }));
    let ink = if ui.is_enabled() { look.text } else { look.soft };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(panel::TEXT), ink);
    held
}

impl App {
    pub(super) fn icon_button(&mut self, ui: &mut Ui, name: &str, enabled: bool, on: bool, tip: &str) -> bool {
        let look = Look::of(ui);
        let tint = match (enabled, on) {
            (false, _) => look.soft.gamma_multiply(0.6),
            (_, true) => TEAL,
            _ => look.text,
        };
        let sense = if enabled { Sense::click() } else { Sense::hover() };
        let (rect, r) = ui.allocate_exact_size(Vec2::splat(20.), sense);
        if let Some(image) = self.icon(&format!("{name}:white")) {
            image.tint(tint).paint_at(ui, rect);
        }
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, tip));
        let r = if tip.is_empty() { r } else { r.tip(tip) };
        r.clicked()
    }

    /// The arrow that gives a row its value of the style back, `revertible`.
    fn revert_button(&mut self, ui: &mut Ui, changed: bool, tip: &str) -> bool {
        if !changed || !ui.is_enabled() {
            ui.allocate_exact_size(Vec2::splat(20.), Sense::hover());
            return false;
        }
        let tip = self.tr(tip);
        self.icon_button(ui, "undo", true, true, &tip)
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
            None => Styles::read(&self.desktop.config.settings, catalog, &self.cat),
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
        panel::show(ctx, "text_panel", anchor, canvas, |ui| {
            ui.set_width(498.);
            ui.add_enabled_ui(!tool.layout.missing, |ui| {
                self.text_input(ui, tool, &mut asked);
                self.style_row(ui, tool, styles, stored, &mut asked);
            });
            self.font_row(ui, tool, catalog, kept.as_ref(), &mut asked);
            ui.add_enabled_ui(!tool.layout.missing, |ui| {
                self.height_and_depth(ui, tool, kept.as_ref(), &mut asked);
                if tool.layout.missing {
                    tool.advanced = false;
                }
                self.advanced_rows(ui, tool, kept.as_ref(), only, &mut asked);
                if !only {
                    panel::separator(ui);
                    self.operation_row(ui, kind, &mut asked.kind);
                }
            });
            panel::separator(ui);
            let width = ui.min_rect().width();
            let icon = self.icon("toolbar_tooltip");
            let first = styles.items.first().map(|s| s.write());
            ui.horizontal(|ui| {
                let drag = (self.tr("Drag"), self.tr("Position on surface"));
                panel::help(ui, icon, &[drag]);
                let changed = first.is_some_and(|f| f != tool.current().write());
                let reset = Button::new(self.tr("Reset"));
                let hint = self.tr("Reset all options except the text and operation");
                if ui.add_enabled(changed && !tool.layout.missing, reset).tip(hint).clicked() {
                    asked.style = Some(super::styles::Action::Load(0));
                }
                asked.done = panel::right(ui, width, |ui| ui.button(self.tr("Done")).clicked());
            });
        });
        // Escape answers a question before it closes the panel.
        let asking = self.emboss_fonts.prompt.is_some();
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
        if asked.rebuild || asked.kind.is_some() {
            // A style may bring another font.
            if !tool.layout.resolved {
                tool.layout.resolve(catalog, &mut tool.font);
            }
            self.rebuild_text(tool, asked.kind.unwrap_or(kind), asked.slides);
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
        let position = emboss_position(&self.editor.scene, &self.camera);
        self.editor.edit(|s| {
            let mut at = Spot::default();
            let made = match create.object {
                Some(i) => {
                    at = create.at.unwrap_or_else(|| emboss::top(s, i));
                    emboss::add_part(s, i, create.kind, at, &settings)?
                }
                None => emboss::add_object(s, position, &settings)?,
            };
            let (i, j) = emboss::find(s, made).ok_or("No editable volume")?;
            s.selected = [i].into();
            s.focus = (s.model.objects[i].volumes.len() > 1).then_some(made);
            let o = &mut s.model.objects[i];
            if let Some(angle) = style.angle {
                emboss::turn(&mut o.volumes[j].transform, o.instances[at.instance].transform, -angle.to_degrees());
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
    fn rebuild_text(&mut self, tool: &mut TextTool, kind: Kind, slides: bool) {
        if tool.empty() {
            return;
        }
        let (id, settings) = (tool.volume, tool.settings());
        let (turned, above) = (tool.angle, tool.distance.unwrap_or(0.));
        let from = tool.lifted;
        let result = self.editor.stroke(slides, |s| emboss::remake(s, id, kind, &settings, turned, [from, above]));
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

    fn text_input(&mut self, ui: &mut Ui, tool: &mut TextTool, asked: &mut Asked) {
        let points = tool.size * 2.835;
        let index = tool.layout.properties.collection_number.unwrap_or(0);
        let family = input_font(ui.ctx(), &tool.font, index).unwrap_or(FontFamily::Proportional);
        let edit = egui::TextEdit::multiline(&mut tool.text)
            .font(FontId::new(points.clamp(18., 60.), family))
            .desired_width(f32::INFINITY)
            .desired_rows(1);
        let response = ScrollArea::vertical()
            .id_salt("emboss text")
            .max_height(72.)
            .min_scrolled_height(72.)
            .show(ui, |ui| ui.add_sized([ui.available_width(), 72.], edit))
            .inner;
        asked.rebuild |= response.changed();
        let mut warnings = vec![];
        let mut warn = |text: &str| warnings.push(self.tr(text));
        if tool.empty() {
            warn("Embossed text cannot contain only white spaces.");
        }
        if !can_write(&tool.font, tool.layout.properties.collection_number, &tool.text) {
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
        if points > 60. {
            warn("Too tall, diminished font height inside text input.");
        }
        if points < 18. {
            warn("Too small, enlarged font height inside text input.");
        }
        if tool.text.trim_end().contains('\n') && matches!(properties.align.0, H::Center | H::Right) {
            warn("Text doesn't show current horizontal alignment.");
        }
        if !warnings.is_empty() {
            let place = Rect::from_min_size(response.rect.right_bottom() - vec2(22., 20.), Vec2::splat(18.));
            if let Some(image) = self.icon("obj_warning") {
                image.paint_at(ui, place);
            }
            ui.interact(place, Id::new("text warnings"), Sense::hover()).tip(warnings.join("\n"));
        }
    }

    fn style_row(
        &mut self,
        ui: &mut Ui,
        tool: &TextTool,
        styles: &mut Styles,
        stored: Option<usize>,
        asked: &mut Asked,
    ) {
        use super::styles::Action;
        let current = tool.current();
        let name = tool.layout.metadata.as_ref().map_or_else(String::new, |c| c.name.clone());
        let modified = stored.is_some_and(|i| current.write() != styles.items[i].write());
        ui.horizontal(|ui| {
            named(ui, INPUT, &self.tr("Style"), stored.is_none());
            let shown = if modified { format!("{name} (modified)") } else { name.clone() };
            let combo = crate::controls::ComboBox::from_id_salt("emboss style").width(280.).selected_text(shown);
            let hint = if modified { "Modified style \"%1%\"" } else { "Current style is \"%1%\"" };
            let response = combo.show_ui(ui, |ui| {
                for (i, style) in styles.items.iter().enumerate() {
                    if row(ui, stored == Some(i), &style.config.name).clicked() {
                        if modified && stored != Some(i) {
                            self.emboss_fonts.prompt = Some(Prompt::Load(i));
                        } else {
                            asked.style = Some(Action::Load(i));
                        }
                        ui.close();
                    }
                }
            });
            response.response.tip(self.tr(hint).replace("%1%", &name));
            let tip = if stored.is_some() { "Rename current style." } else { "Can't rename temporary style." };
            let tip = self.tr(tip);
            if self.icon_button(ui, "edit_button", stored.is_some(), false, &tip)
                && let Some(i) = stored
            {
                self.emboss_fonts.prompt = Some(Prompt::Rename(i, name.clone()));
            }
            let tip = match stored {
                None => self.tr("First Add style to list."),
                Some(_) if modified => self.tr("Save %1% style").replace("%1%", &name),
                Some(_) => self.tr("No changes to save."),
            };
            if self.icon_button(ui, "save", modified, false, &tip)
                && let Some(i) = stored
            {
                asked.style = Some(Action::Save(i));
            }
            let valid = current.config.source == fonts::SOURCE;
            let tip = match (valid, stored) {
                (false, None) => self.tr("Only valid font can be added to style."),
                (_, None) => self.tr("Add style to my list."),
                _ => self.tr("Save as new style."),
            };
            if self.icon_button(ui, "add_copies", valid || stored.is_some(), false, &tip) {
                match stored {
                    None => asked.style = Some(Action::Add(styles.unique_name(&name))),
                    Some(_) => self.emboss_fonts.prompt = Some(Prompt::Add(styles.unique_name(&name))),
                }
            }
            let can = stored.is_some() && styles.items.len() > 1;
            let tip = if can {
                self.tr("Delete \"%1%\" style.")
            } else if styles.items.len() == 1 {
                self.tr("Can't delete \"%1%\". It is last style.")
            } else {
                self.tr("Can't delete temporary style \"%1%\".")
            };
            if self.icon_button(ui, "delete", can, false, &tip.replace("%1%", &name))
                && let Some(i) = stored
            {
                self.emboss_fonts.prompt = Some(Prompt::Delete(i));
            }
        });
    }

    fn font_row(
        &mut self,
        ui: &mut Ui,
        tool: &mut TextTool,
        catalog: &fonts::Catalog,
        stored: Option<&Style>,
        asked: &mut Asked,
    ) {
        let changed = stored.is_some_and(|s| {
            let p = &s.config.properties;
            let now = &tool.layout.properties;
            p.face_name != now.face_name || p.boldness != now.boldness || p.skew != now.skew
        });
        if tool.layout.missing
            && let Some(config) = &tool.layout.metadata
        {
            let requested = config.properties.face_name.as_deref().unwrap_or(&config.path);
            let replacement = tool.layout.face.as_ref().map_or(" --- ", |face| &face.name);
            let warning = self.tr("Can't load exactly same font (\"%1%\"). Application selected a similar one (\"%2%\"). You have to specify font for enable edit text.")
                .replace("%1%", requested).replace("%2%", replacement);
            ui.add(Label::new(RichText::new(warning).color(ui.visuals().warn_fg_color)).wrap());
        }
        ui.horizontal(|ui| {
            named(ui, INPUT, &self.tr("Font"), changed || stored.is_none());
            let name = tool.layout.face.as_ref().map_or_else(
                || tool.font.file_name().and_then(|v| v.to_str()).unwrap_or(" --- ").to_owned(),
                |face| face.name.clone(),
            );
            let layout = &mut tool.layout;
            if let Some(face) = layout.picker.show(ui, &self.cat, catalog, &name, &tool.text) {
                layout.select(face, &mut tool.font, false);
                asked.rebuild = true;
            }
            if layout.missing {
                let apply = Button::new(self.tr("Apply"));
                if ui.add_enabled(layout.face.is_some(), apply).clicked()
                    && let Some(face) = layout.face.clone()
                {
                    layout.select(face, &mut tool.font, false);
                    asked.rebuild = true;
                }
                return;
            }
            let face = layout.face.clone();
            let italic = face.as_ref().is_some_and(fonts::Face::italic) || layout.properties.skew.is_some();
            let tip = self.tr(if italic { "Unset italic" } else { "Set italic" });
            let icon = if italic { "make_unitalic" } else { "make_italic" };
            if self.icon_button(ui, icon, face.is_some(), italic, &tip) {
                layout.set_italic(!italic, catalog, &mut tool.font);
                asked.rebuild = true;
            }
            let bold = face.as_ref().is_some_and(|f| f.weight >= 600) || layout.properties.boldness.is_some();
            let tip = self.tr(if bold { "Unset bold" } else { "Set bold" });
            let icon = if bold { "make_unbold" } else { "make_bold" };
            if self.icon_button(ui, icon, face.is_some(), bold, &tip) {
                layout.set_bold(!bold, catalog, &mut tool.font);
                asked.rebuild = true;
            }
            if self.revert_button(ui, changed, "Revert font changes.")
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
        });
    }

    fn height_and_depth(&mut self, ui: &mut Ui, tool: &mut TextTool, stored: Option<&Style>, asked: &mut Asked) {
        let inches = self.desktop.flag("use_inches");
        let per = if inches { MM_PER_INCH } else { 1. };
        let unit = if inches { "in" } else { "mm" };
        let height = stored.map(|s| s.config.size_in_mm);
        let changed = height.is_some_and(|h| (h - tool.size).abs() > 1e-4);
        let mut value = tool.size / per;
        let places = if inches { 2 } else { 1 };
        ui.horizontal(|ui| {
            named(ui, INPUT, &self.tr("Height"), changed || stored.is_none());
            if stepper(ui, &mut value, [0.1, 1.], places, unit) {
                tool.size = (value * per).clamp(0.1, 1000.);
                asked.rebuild = true;
            }
            if self.revert_button(ui, changed, "Revert text size.")
                && let Some(h) = height
            {
                tool.size = h;
                asked.rebuild = true;
            }
        });
        let depth = stored.map(|s| s.depth);
        let changed = depth.is_some_and(|d| (d - tool.depth).abs() > 1e-6);
        let mut value = tool.depth as f32 / per;
        let places = if inches { 3 } else { 2 };
        ui.horizontal(|ui| {
            named(ui, INPUT, &self.tr("Depth"), changed || stored.is_none());
            if stepper(ui, &mut value, [0.1, 1.], places, unit) {
                tool.depth = f64::from(value * per).clamp(0.01, 1e4);
                asked.rebuild = true;
            }
            if self.revert_button(ui, changed, "Revert embossed depth.")
                && let Some(d) = depth
            {
                tool.depth = d;
                asked.rebuild = true;
            }
        });
    }

    fn advanced_rows(
        &mut self,
        ui: &mut Ui,
        tool: &mut TextTool,
        stored: Option<&Style>,
        only: bool,
        asked: &mut Asked,
    ) {
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 28.), Sense::click());
        let look = Look::of(ui);
        if tool.advanced || r.hovered() {
            ui.painter().rect_filled(rect, 0., TEAL.gamma_multiply(0.5));
        }
        let c = rect.left_center() + vec2(13., 0.);
        let arrow = if tool.advanced {
            vec![c + vec2(-4., -3.), c + vec2(4., -3.), c + vec2(0., 4.)]
        } else {
            vec![c + vec2(-3., -4.), c + vec2(4., 0.), c + vec2(-3., 4.)]
        };
        ui.painter().add(Shape::convex_polygon(arrow, look.text, Stroke::NONE));
        let name = self.tr("Advanced");
        let font = FontId::proportional(panel::TEXT);
        ui.painter().text(rect.left_center() + vec2(26., 0.), Align2::LEFT_CENTER, &name, font, look.text);
        r.widget_info(|| WidgetInfo::labeled(WidgetType::CollapsingHeader, true, &name));
        if r.clicked() {
            tool.advanced = !tool.advanced;
        }
        if !tool.advanced {
            return;
        }
        ui.spacing_mut().item_spacing.y = 10.;
        ui.spacing_mut().indent = INDENT;
        ui.visuals_mut().indent_has_left_vline = false;
        ui.indent("emboss advanced", |ui| {
            self.surface_rows(ui, tool, stored, only, asked);
            self.align_row(ui, tool, stored, asked);
            self.sliders(ui, tool, stored, asked);
            self.placement_rows(ui, tool, stored, only, asked);
        });
    }

    fn surface_rows(
        &mut self,
        ui: &mut Ui,
        tool: &mut TextTool,
        stored: Option<&Style>,
        only: bool,
        asked: &mut Asked,
    ) {
        let changed = stored.is_some_and(|s| s.surface != tool.surface);
        ui.add_enabled_ui(tool.surface || !only, |ui| {
            ui.horizontal(|ui| {
                named(ui, ADVANCED, &self.tr("Use surface"), changed);
                if ui.add(Checkbox::without_text(&mut tool.surface)).changed() {
                    if tool.surface {
                        tool.distance = None;
                    }
                    asked.rebuild = true;
                }
                if self.revert_button(ui, changed, "Revert using of model surface.")
                    && let Some(s) = stored
                {
                    tool.surface = s.surface;
                    asked.rebuild = true;
                }
            });
        });
        // Letters that follow the surface one by one are not made yet.
        ui.add_enabled_ui(false, |ui| {
            ui.horizontal(|ui| {
                named(ui, ADVANCED, &self.tr("Per glyph"), false);
                ui.add(Checkbox::without_text(&mut tool.layout.properties.per_glyph));
            });
        });
    }

    fn align_row(&mut self, ui: &mut Ui, tool: &mut TextTool, stored: Option<&Style>, asked: &mut Asked) {
        let def = stored.map(|s| s.config.properties.align);
        let changed = def.is_some_and(|a| a != tool.layout.properties.align);
        ui.horizontal(|ui| {
            named(ui, ADVANCED, &self.tr("Alignment"), changed);
            let align = &mut tool.layout.properties.align;
            for (value, icon, label) in [
                (H::Left, "align_horizontal_left", "Left"),
                (H::Center, "align_horizontal_center", "Center"),
                (H::Right, "align_horizontal_right", "Right"),
            ] {
                let tip = self.cat.context("Alignment", label).to_owned();
                if self.icon_button(ui, icon, true, align.0 == value, &tip) && align.0 != value {
                    align.0 = value;
                    asked.rebuild = true;
                }
            }
            ui.add_space(10.);
            for (value, icon, label) in [
                (V::Top, "align_vertical_top", "Top"),
                (V::Center, "align_vertical_center", "Middle"),
                (V::Bottom, "align_vertical_bottom", "Bottom"),
            ] {
                let tip = self.cat.context("Alignment", label).to_owned();
                if self.icon_button(ui, icon, true, align.1 == value, &tip) && align.1 != value {
                    align.1 = value;
                    asked.rebuild = true;
                }
            }
            if self.revert_button(ui, changed, "Revert alignment.")
                && let Some(a) = def
            {
                *align = a;
                asked.rebuild = true;
            }
        });
    }

    /// Character gap, line gap, boldness and skew. Zero is stored as no value.
    fn sliders(&mut self, ui: &mut Ui, tool: &mut TextTool, stored: Option<&Style>, asked: &mut Asked) {
        let index = tool.layout.properties.collection_number.unwrap_or(0);
        if tool.layout.spacing.is_none_or(|(cached, _)| cached != index) {
            tool.layout.read_font(&tool.font);
        }
        let half = tool.layout.spacing.map_or(0, |(_, limit)| limit) as f32;
        let multiline = tool.text.trim_end().contains('\n');
        let p = &tool.layout.properties;
        let def = stored.map(|s| &s.config.properties);
        let mut values = [
            p.char_gap.map_or(0., |v| v as f32),
            p.line_gap.map_or(0., |v| v as f32),
            p.boldness.unwrap_or(0.),
            p.skew.unwrap_or(0.),
        ];
        let defaults = def.map(|d| {
            [
                d.char_gap.map_or(0., |v| v as f32),
                d.line_gap.map_or(0., |v| v as f32),
                d.boldness.unwrap_or(0.),
                d.skew.unwrap_or(0.),
            ]
        });
        let points = self.tr("points");
        let rows = [
            ("Char gap", "Distance between characters", "Revert gap between characters", half),
            ("Line gap", "Distance between lines", "Revert gap between lines", half),
            // The ascent times the half of a point that `limits.boldness.gui` allows.
            ("Boldness", "Tiny / Wide glyphs", "Undo boldness", half),
            ("Skew ratio", "Italic strength ratio", "Undo letter's skew", 1.),
        ];
        let mut touched = false;
        for (k, (label, hint, undo, limit)) in rows.into_iter().enumerate() {
            let changed = defaults.is_some_and(|d| (d[k] - values[k]).abs() > 1e-4);
            ui.add_enabled_ui(limit > 0. && (k != 1 || multiline), |ui| {
                ui.horizontal(|ui| {
                    named(ui, ADVANCED, &self.tr(label), changed);
                    let text = if k == 3 { format!("{:.2}", values[k]) } else { format!("{:.0} {points}", values[k]) };
                    let before = values[k];
                    let range = -limit..=limit;
                    ui.scope(|ui| bar(ui, label, &mut tool.typing, &mut values[k], range, &text))
                        .response
                        .tip(self.tr(hint));
                    let released = ui.input(|i| i.pointer.any_released() || i.key_pressed(Key::Enter));
                    let dirty = Id::new((label, "dirty"));
                    let was: bool = ui.data(|d| d.get_temp(dirty)).unwrap_or(false);
                    let now = was || before != values[k];
                    touched |= now && released;
                    ui.data_mut(|d| d.insert_temp(dirty, now && !released));
                    let tip = self.tr("Edit");
                    if self.icon_button(ui, "edit_button", true, false, &tip) {
                        tool.typing = Some(label);
                    }
                    if self.revert_button(ui, changed, undo)
                        && let Some(d) = defaults
                    {
                        values[k] = d[k];
                        touched = true;
                    }
                });
            });
        }
        let p = &mut tool.layout.properties;
        let whole = |v: f32| (v.round() != 0.).then_some(v.round() as i32);
        p.char_gap = whole(values[0]);
        p.line_gap = whole(values[1]);
        p.boldness = (values[2].round() != 0.).then_some(values[2].round());
        p.skew = (values[3].abs() > 0.005).then_some(values[3]);
        asked.rebuild |= touched;
    }

    /// From surface, rotation, the collection and the button that turns the text to the camera.
    fn placement_rows(
        &mut self,
        ui: &mut Ui,
        tool: &mut TextTool,
        stored: Option<&Style>,
        only: bool,
        asked: &mut Asked,
    ) {
        let inches = self.desktop.flag("use_inches");
        let per = if inches { MM_PER_INCH } else { 1. };
        let def = stored.map(|s| s.distance.unwrap_or(0.));
        let mut value = tool.distance.unwrap_or(0.) / per;
        let changed = def.is_some_and(|d| (d - value * per).abs() > 1e-4);
        ui.add_enabled_ui(!tool.surface && !only, |ui| {
            ui.horizontal(|ui| {
                named(ui, ADVANCED, &self.tr("From surface"), changed);
                let limit = 2. * tool.depth as f32 / per;
                let text = format!("{value:.2} {}", if inches { "in" } else { "mm" });
                let hint = self.tr("Distance of the center of the text to the model surface.");
                let before = value;
                let held = ui.scope(|ui| bar(ui, "From surface", &mut tool.typing, &mut value, -limit..=limit, &text));
                held.response.tip(hint);
                if value != before {
                    asked.slides = held.inner;
                    tool.distance = (value != 0.).then_some(value * per);
                    asked.rebuild = true;
                }
                if self.revert_button(ui, changed, "Undo translation")
                    && let Some(d) = def
                {
                    tool.distance = (d != 0.).then_some(d);
                    asked.rebuild = true;
                }
            });
        });
        let def = stored.map(|s| -s.angle.unwrap_or(0.).to_degrees());
        let changed = def.is_some_and(|d| (d - tool.angle).abs() > 1e-3);
        ui.horizontal(|ui| {
            named(ui, ADVANCED, &self.tr("Rotation"), changed);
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
            if self.revert_button(ui, changed, "Undo rotation")
                && let Some(d) = def
            {
                tool.angle = d;
                asked.rebuild = true;
            }
            if !only {
                let upright = !self.emboss_fonts.free;
                let tip = self.tr(if upright {
                    "Unlock the text's rotation when moving text along the object's surface."
                } else {
                    "Lock the text's rotation when moving text along the object's surface."
                });
                let icon = if upright { "lock_closed" } else { "lock_open" };
                if self.icon_button(ui, icon, true, false, &tip) {
                    self.emboss_fonts.free = upright;
                }
            }
        });
        if tool.layout.collection_count > 1 {
            let mut index = tool.layout.properties.collection_number.unwrap_or(0);
            let before = index;
            ui.horizontal(|ui| {
                named(ui, ADVANCED, &self.tr("Collection"), false);
                let combo = crate::controls::ComboBox::from_id_salt("font collection").width(168.);
                let hint = self.tr("Select from True Type Collection.");
                combo
                    .selected_text(index.to_string())
                    .show_ui(ui, |ui| {
                        for i in 0..tool.layout.collection_count {
                            if row_value(ui, &mut index, i, i.to_string()).clicked() {
                                ui.close();
                            }
                        }
                    })
                    .response
                    .tip(hint);
            });
            if index != before {
                tool.layout.properties.collection_number = (index != 0).then_some(index);
                asked.rebuild = true;
            }
        }
        let hint = self.tr("Orient the text towards the camera.");
        asked.face_camera = ui.button(self.tr("Set text to face camera")).tip(hint).clicked();
    }

    /// `draw_model_type`
    pub(super) fn operation_row(&mut self, ui: &mut Ui, kind: Kind, asked: &mut Option<Kind>) {
        let mut chosen = kind;
        ui.horizontal(|ui| {
            named(ui, INPUT, &self.tr("Operation"), false);
            let join = self.tr("Join");
            let tip = self.tr("Click to change text into object part.");
            radio_value(ui, &mut chosen, Kind::ModelPart, join).tip(tip);
            let cut = self.cat.context("EmbossOperation", "Cut").to_owned();
            let tip = self.tr("Click to change part type into negative volume.");
            radio_value(ui, &mut chosen, Kind::NegativeVolume, cut).tip(tip);
            if self.desktop.effective_mode() != orca_config::defs::Mode::Simple {
                let modifier = self.tr("Modifier");
                let tip = self.tr("Click to change part type into modifier.");
                radio_value(ui, &mut chosen, Kind::ParameterModifier, modifier).tip(tip);
            }
        });
        if chosen != kind {
            *asked = Some(chosen);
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
        match action {
            Action::Load(j) if j < updated.items.len() => {
                updated.active = j;
                load = true;
            }
            Action::Load(_) => return false,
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

/// A number with the buttons of `ImGui::InputFloat`.
pub(super) fn stepper(ui: &mut Ui, value: &mut f32, [step, fast]: [f32; 2], places: usize, unit: &str) -> bool {
    let field =
        DragValue::new(value).speed(0.).fixed_decimals(places).suffix(format!(" {unit}")).update_while_editing(false);
    let mut changed = ui.add_sized([104., 28.], field).changed();
    let by = if ui.input(|i| i.modifiers.command) { fast } else { step };
    for (sign, text) in [(-1., "-"), (1., "+")] {
        if ui.add_sized([28., 28.], Button::new(text)).clicked() {
            *value += sign * by;
            changed = true;
        }
    }
    changed
}

fn can_write(font: &Path, index: Option<u32>, text: &str) -> bool {
    let Ok(bytes) = std::fs::read(font) else { return false };
    ttf_parser::Face::parse(&bytes, index.unwrap_or(0))
        .is_ok_and(|face| text.chars().all(|c| c.is_control() || face.glyph_index(c).is_some()))
}
