//! "Publish 3MF": writes chosen settings into a project for others, and applies those of an
//! opened file to the user's own presets (PublishSettingsDialog.cpp, Plater::export_published_3mf).
pub(crate) mod choices;
use super::*;
use choices::{Area, Choices, Filter, Missing, Need, Selection};
use orca_config::{DynamicConfig, mixer};
use orca_presets::publish;
use orca_project::{SaveStrategy, store_bbs_3mf};

#[derive(Default)]
pub struct Publish {
    dialog: Option<Dialog>,
    last: Option<Selection>,
}
impl Publish {
    pub fn open(&self) -> bool {
        self.dialog.is_some()
    }
}
struct Dialog {
    config: DynamicConfig,
    choices: Choices,
    area: Area,
    /// The chosen page of each area.
    pages: [usize; 3],
    text: String,
    /// Shows only the rows that are checked, or only the others.
    only: Option<bool>,
    missing: Vec<Missing>,
}
enum Answer {
    Publish,
    Cancel,
}

pub(crate) fn rgb(hex: &str) -> Color32 {
    let hex = if hex.is_empty() { "#D9D9D9" } else { hex };
    let [r, g, b, _] = orca_config::flush::parse_color4(hex);
    Color32::from_rgb(r, g, b)
}
pub(crate) fn chip(ui: &mut Ui, color: Color32, text: &str) -> Response {
    let ink = if color.intensity() > 0.5 { Color32::BLACK } else { Color32::WHITE };
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(18.), Sense::hover());
    ui.painter().rect_filled(rect, 3., color);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(11.), ink);
    response
}
/// `mixed_gradient_ramp`: the colours from the bottom to the top of the model.
pub(crate) fn ramp(c: &DynamicConfig, slot: usize, steps: usize) -> Vec<Color32> {
    let ids = choices::components(c, slot);
    let [a, b] = ids[..] else { return vec![] };
    let text = |key: &str| c.strings(key).and_then(|v| v.get(slot)).map_or("", String::as_str);
    let mut curve = mixer::parse_gradient_curve(text("filament_mixed_gradient_curve"));
    if curve.len() < 2 {
        let range = mixer::scan_gradient_range(text("filament_mixed_gradient_range"))
            .filter(|r| r.iter().all(|v| *v > 0. && *v < 1.))
            .unwrap_or([0.1, 0.9]);
        curve = mixer::parse_gradient_curve(&format!("0,{}|1,{}", range[0], range[1]));
    }
    let hex = |id: u32| {
        let color = choices::color(c, (id as usize).wrapping_sub(1));
        if color.is_empty() { "#D9D9D9" } else { color }
    };
    let colors = [hex(a).to_owned(), hex(b).to_owned()];
    (0..steps)
        .map(|i| {
            let share = mixer::sample_gradient_curve(&curve, (i as f64 + 0.5) / steps as f64);
            let weights = [(share * 10_000.).round() as i32, ((1. - share) * 10_000.).round() as i32];
            rgb(&mixer::blend_color_multi(&colors, &weights))
        })
        .collect()
}
/// The shares of the components, or the course of a gradient.
pub(crate) fn mixed_visual(ui: &mut Ui, c: &DynamicConfig, slot: usize) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().min(420.), 28.), Sense::hover());
    let part = |from: f32, to: f32| {
        Rect::from_x_y_ranges(rect.left() + rect.width() * from..=rect.left() + rect.width() * to, rect.y_range())
    };
    if choices::is_gradient(c, slot) && choices::components(c, slot).len() == 2 {
        let colors = ramp(c, slot, 64);
        let n = colors.len() as f32;
        for (i, color) in colors.into_iter().enumerate() {
            ui.painter().rect_filled(part(i as f32 / n, (i + 1) as f32 / n), 0., color);
        }
        return;
    }
    let ids = choices::components(c, slot);
    let mut from = 0.;
    for (id, share) in ids.iter().zip(choices::ratios(c, slot, ids.len())) {
        let color = rgb(choices::color(c, (*id as usize).wrapping_sub(1)));
        let ink = if color.intensity() > 0.5 { Color32::BLACK } else { Color32::WHITE };
        let rect = part(from, from + share as f32);
        ui.painter().rect_filled(rect, 0., color);
        let text = format!("{id}: {}%", (share * 100. + 0.5) as i32);
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(12.), ink);
        from += share as f32;
    }
}

impl Dialog {
    fn new(app: &App) -> Self {
        let config = app.editor.scene.config.clone();
        let bundle = app.settings.bundle.as_ref();
        // The sidebar shows a filament without its "@printer" part.
        let names: Vec<_> = bundle
            .into_iter()
            .flat_map(|b| b.filament_names.iter().map(move |n| (b, n)))
            .map(|(b, name)| {
                let alias = b.filaments.find(name).map(|p| p.alias.as_str()).filter(|a| !a.is_empty()).unwrap_or(name);
                let bare = alias.split('@').next().unwrap_or_default().trim_end();
                if bare.is_empty() { alias } else { bare }.to_owned()
            })
            .collect();
        let bambu = bundle
            .and_then(|b| b.vendors.get("BBL"))
            .is_some_and(|v| v.models.contains_key(config.string("printer_model").unwrap_or_default()));
        let dirty = bundle.map(publish::dirty_keys).unwrap_or_default();
        let mut choices = Choices::new(&config, &app.editor.scene.model, &names, bambu, &dirty, &app.cat);
        if let Some(last) = &app.publish.last {
            choices.restore(last);
        }
        let first = |area| choices.pages.iter().position(|p| p.area == area).unwrap_or(0);
        let pages = Area::ALL.map(first);
        Self { config, choices, area: Area::Printer, pages, text: String::new(), only: None, missing: vec![] }
    }
    fn page(&self) -> usize {
        self.pages[self.area as usize]
    }
    fn show(&mut self, i: usize) {
        self.area = self.choices.pages[i].area;
        self.pages[self.area as usize] = i;
    }
    fn refresh(&mut self, cat: &Language) {
        let text = self.text.to_lowercase();
        let filter = self.only.map_or(Filter::Text(&text), Filter::Checked);
        let first = self.choices.filter(filter, cat);
        let here = self.choices.pages.get(self.page()).is_some_and(|p| p.rows.iter().any(|r| r.shown));
        if let Some(first) = first.filter(|_| !here) {
            self.show(first);
        }
    }
    fn menu(&mut self, ui: &mut Ui, cat: &Language) {
        let page = self.page();
        for (label, on) in [("Select All", true), ("Deselect All", false)] {
            if ui.button(cat.tr(label)).clicked() {
                self.choices.set_all(on);
                ui.close();
            }
        }
        ui.separator();
        for (label, on) in [("Select visible", true), ("Deselect visible", false)] {
            if ui.button(cat.tr(label)).clicked() {
                if let Some(page) = self.choices.pages.get_mut(page).filter(|p| p.open() && !p.full) {
                    page.rows.iter_mut().filter(|r| r.shown).for_each(|r| r.checked = on);
                }
                // The changed rows would all vanish from a list of the others.
                if self.only == Some(!on) {
                    self.only = None;
                    self.text.clear();
                    self.refresh(cat);
                }
                ui.close();
            }
        }
        ui.separator();
        for (label, want) in [("Filter selected", true), ("Filter non-selected", false)] {
            if ui.button(cat.tr(label)).clicked() {
                self.only = Some(want);
                self.refresh(cat);
                ui.close();
            }
        }
    }
    fn tabs(&mut self, ui: &mut Ui, cat: &Language) {
        let marked = |title: &str, on: bool| if on { format!("{title} •") } else { title.to_owned() };
        ui.horizontal(|ui| {
            for area in Area::ALL {
                let on = self.choices.pages.iter().any(|p| p.area == area && p.selected());
                let title = RichText::new(marked(cat.tr(area.title()), on)).size(15.);
                ui.selectable_value(&mut self.area, area, title);
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let chosen = &mut self.pages[self.area as usize];
            for (i, page) in self.choices.pages.iter().enumerate().filter(|(_, p)| p.area == self.area) {
                if page.area == Area::Filament {
                    let color = if page.mixed && choices::is_gradient(&self.config, page.slot) {
                        ramp(&self.config, page.slot, 1).first().copied().unwrap_or(rgb(""))
                    } else {
                        rgb(choices::color(&self.config, page.slot))
                    };
                    chip(ui, color, &(page.slot + 1).to_string());
                }
                ui.selectable_value(chosen, i, marked(&page.title, page.selected()));
            }
        });
    }
    fn rows(&mut self, ui: &mut Ui, cat: &Language) {
        let i = self.page();
        if self.choices.pages.get(i).is_none_or(|p| p.area != self.area) {
            return;
        }
        if self.area == Area::Filament {
            ui.horizontal_wrapped(|ui| {
                let page = &mut self.choices.pages[i];
                let tip = if page.mixed {
                    "Publish this mixed filament and enable + Full Publish its component filaments"
                } else {
                    "Publish this filament slot in the 3MF file"
                };
                let mixed = page.mixed;
                if crate::controls::tick(ui, &mut page.enabled, cat.tr("Enable")).tip(cat.tr(tip)).changed() && mixed {
                    self.choices.enabled(i);
                }
                let page = &mut self.choices.pages[i];
                if page.enabled && !page.mixed {
                    crate::controls::tick(ui, &mut page.full, cat.tr("Full Publish"))
                        .tip(cat.tr("Embed the entire filament of this slot in the 3MF file"));
                }
            });
        }
        let page = &mut self.choices.pages[i];
        if page.mixed {
            mixed_visual(ui, &self.config, page.slot);
        }
        if !page.open() {
            return;
        }
        if !page.rows.iter().any(|r| r.shown) {
            let text = match self.only {
                _ if page.mixed => "Mixed filament - published as a whole when \"Enable\" above is selected",
                Some(true) => "No selected items...",
                Some(false) => "All items selected...",
                None => "No matching items...",
            };
            ui.weak(cat.tr(text));
            return;
        }
        let editable = !page.full;
        ScrollArea::vertical().id_salt(i).auto_shrink(false).show(ui, |ui| {
            let mut group = "";
            for row in page.rows.iter_mut().filter(|r| r.shown) {
                if row.group != group {
                    group = &row.group;
                    ui.add_space(6.);
                    ui.strong(group);
                }
                ui.horizontal(|ui| {
                    ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                    let label = RichText::new(&row.label);
                    let label = if row.dirty { label.strong() } else { label };
                    ui.scope(|ui| {
                        ui.set_width(300.);
                        ui.add_enabled(editable, Checkbox::new(&mut row.checked, label));
                    });
                    if row.need == Need::Color {
                        chip(ui, rgb(&row.value), "");
                    }
                    ui.label(format!("{} {}", row.value.replace('\n', " "), row.unit));
                });
            }
        });
    }
    fn contents(&mut self, ui: &mut Ui, cat: &Language) -> Option<Answer> {
        crate::controls::title(ui, cat.tr("Publish 3MF"));
        ui.label(cat.tr("Select which settings to be published in the 3MF file"));
        ui.horizontal(|ui| {
            let edit = TextEdit::singleline(&mut self.text).hint_text(cat.tr("Type to filter...")).desired_width(280.);
            let edit = ui.add(edit);
            if edit.changed() || edit.clicked() && self.only.is_some() {
                self.only = None;
                self.refresh(cat);
            }
            match self.only {
                None => {
                    for (label, on) in [("All", true), ("None", false)] {
                        if ui.link(cat.tr(label)).clicked() {
                            self.choices.set_all(on);
                        }
                    }
                }
                Some(want) => {
                    let label = cat.tr(if want { "Filter selected" } else { "Filter non-selected" });
                    if ui.link(format!("{label} ×")).clicked() {
                        self.only = None;
                        self.refresh(cat);
                    }
                }
            }
            ui.menu_button("☰", |ui| self.menu(ui, cat));
        });
        self.tabs(ui, cat);
        let height = (ui.ctx().content_rect().height() - 260.).clamp(120., 430.);
        ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
            ui.set_min_height(height);
            self.rows(ui, cat);
        });
        ui.separator();
        let mut answer = None;
        ui.horizontal(|ui| {
            for (label, url) in [
                ("Wiki Guide", "https://www.orcaslicer.com/wiki/publishing_3mf/publish_3mf"),
                ("Video Guide", "https://www.youtube.com/watch?v=-xt1N29UIOg"),
            ] {
                ui.hyperlink_to(cat.tr(label), url).tip(url);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button(cat.tr("Cancel")).clicked() {
                    answer = Some(Answer::Cancel);
                }
                if ui.button(cat.tr("OK")).clicked() {
                    self.missing = self.choices.missing();
                    if self.missing.is_empty() {
                        answer = Some(Answer::Publish);
                    }
                }
            });
        });
        answer
    }
    /// Mixed filaments that depend on a filament without its material.
    fn warning(&mut self, ui: &mut Ui, cat: &Language) -> Option<Answer> {
        crate::controls::title(ui, cat.tr("Warning"));
        ui.label(cat.tr("Some mixed filaments rely on filaments that will not be published:"));
        for issue in &self.missing {
            let text = cat.tr(if issue.enabled {
                "%1% needs %2%, whose material will not be published."
            } else {
                "%1% needs %2%, which is not enabled."
            });
            let mix = cat.tr("Filament %d (mixed)").replace("%d", &(issue.mix + 1).to_string());
            let component = cat.tr("Filament %d").replace("%d", &(issue.component + 1).to_string());
            ui.horizontal_wrapped(|ui| {
                chip(ui, rgb(choices::color(&self.config, issue.mix)), &(issue.mix + 1).to_string());
                chip(ui, rgb(choices::color(&self.config, issue.component)), &(issue.component + 1).to_string());
                ui.label(text.replace("%1%", &mix).replace("%2%", &component));
            });
        }
        ui.label(cat.tr(
            "To publish a mixed filament, enable every filament it uses and choose Full Publish or check its Type requirement.",
        ));
        let mut answer = None;
        ui.horizontal(|ui| {
            if ui.button(cat.tr("Publish anyway")).clicked() {
                answer = Some(Answer::Publish);
            }
            if ui.button(cat.tr("Cancel")).clicked() {
                self.missing.clear();
            }
        });
        answer
    }
}

impl App {
    pub fn open_publish(&mut self) {
        self.publish.dialog = Some(Dialog::new(self));
    }
    pub fn publish_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.publish.dialog.take() else { return };
        let modal = Modal::new(Id::new("publish")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 60.).min(620.));
            if dialog.missing.is_empty() { dialog.contents(ui, &self.cat) } else { dialog.warning(ui, &self.cat) }
        });
        let closed = modal.should_close();
        match modal.inner {
            Some(Answer::Cancel) => {}
            Some(Answer::Publish) => {
                let selection = dialog.choices.selection(&dialog.config, self.settings.bundle.as_ref());
                self.publish.last = Some(selection.clone());
                self.export_published(&selection);
            }
            None if closed => {
                // Escape closes the warning first.
                if !std::mem::take(&mut dialog.missing).is_empty() {
                    self.publish.dialog = Some(dialog);
                }
            }
            None => self.publish.dialog = Some(dialog),
        }
    }
    fn export_published(&mut self, selection: &Selection) {
        let name = format!("{}.published.3mf", self.project_stem());
        let project = self.files.project.as_deref().and_then(Path::parent).unwrap_or(Path::new(""));
        let folders =
            [project, Path::new(self.desktop.text("last_export_path")), Path::new(self.desktop.last_folder())];
        let path = match dialog::Chooser::new(self.tr("Publish 3MF file as:"))
            .at(folders)
            .kind(self.tr("3MF files"))
            .save(&name, "3mf")
        {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(e) => return self.message = e,
        };
        match self.write_published(&path, selection) {
            Ok(()) => {
                self.desktop.remember(&crate::files::absolute(&path).unwrap_or_else(|_| path.clone()));
                self.notices.exported(&path);
            }
            Err(e) => {
                self.desktop.record("error", &e);
                self.message = self.tr(
                    "Failed to export the published 3MF file.\nPlease check whether the folder exists online or if other programs have the file open.",
                );
            }
        }
    }
    /// Leaves the open project as it is.
    fn write_published(&mut self, path: &Path, selection: &Selection) -> Result<(), String> {
        let mut project = self.editor.scene.saved(true)?;
        let notices =
            publish::write(&mut project.metadata, &project.config, &selection.keys, selection.materials.clone())
                .map_err(|e| e.to_string())?;
        for notice in notices {
            self.desktop.record("warning", &notice.to_string());
        }
        let mut flags = SaveStrategy::SPLIT_MODEL
            | SaveStrategy::SHARE_MESH
            | SaveStrategy::SILENCE
            | SaveStrategy::MINIMAL_PUBLISHED;
        if self.desktop.flag("export_sources_full_pathnames") {
            flags |= SaveStrategy::FULL_PATH_SOURCES;
        }
        files::replace(path, &store_bbs_3mf(&project, flags).map_err(|e| e.to_string())?)
    }
    /// Applies the settings that came with the project that was just opened.
    pub fn open_published(&mut self, (published, values): scene::Import) -> orca_presets::Result<()> {
        let mut values = values;
        orca_presets::normalize(&mut values)?;
        let bundle = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        bundle.reset_project_embedded_presets();
        let installed = self.desktop.config.settings["filaments"].as_array().cloned().unwrap_or_default();
        let visible = |p: &orca_presets::Preset| {
            p.vendor.is_none() || installed.is_empty() || installed.iter().any(|name| *name == *p.name)
        };
        let applied = bundle.apply_published(&values, &published, &visible)?;
        let config = bundle.full_config_secure()?;
        let scene = &mut self.editor.scene;
        // Complete filaments of the author stay with the project when the reader saves it.
        let mut project = orca_project::Project { presets: bundle.project_embedded_presets()?, ..Default::default() };
        if let Some(opened) = &scene.original {
            project.metadata.clone_from(&opened.metadata);
            project.parts.clone_from(&opened.parts);
        }
        scene.original = Some(project.into());
        scene.artwork = settings::artwork(&self.root, bundle, &config);
        scene.config = config;
        publish::remap_filaments(&mut scene.model, &applied.relocations);
        scene.refresh_bed()?;
        self.view = None;
        for (title, lines) in [
            ("Some published settings could not be applied:", &applied.skipped),
            ("Some filament slots were changed:", &applied.replacements),
        ] {
            if !lines.is_empty() {
                let list: String = lines.iter().map(|line| format!("\n-{line}")).collect();
                self.notices.warn(self.cat.tr(title).to_owned() + &list);
            }
        }
        self.publish.last = Some(Selection {
            keys: published.keys,
            materials: applied.materials,
            legacy: published.print_layout.extruder_ids.is_empty(),
        });
        Ok(())
    }
}
#[cfg(test)]
mod tests;
