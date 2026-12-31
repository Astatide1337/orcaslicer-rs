//! Import and export of presets and the window of preset bundles: ExportConfigsDialog in
//! CreatePresetsDialog.cpp, `MainFrame::load_config_file` and PresetBundleDialog.cpp.
use super::*;
use crate::look;
use orca_presets::{Bundle, Exports, Failure, Imported, Overwrite};

/// What the export window offers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    PrinterBundle,
    FilamentBundle,
    Printers,
    Filaments,
    Processes,
}
use Choice::*;
impl Choice {
    fn text(self) -> &'static str {
        match self {
            PrinterBundle => "Printer config bundle(.orca_printer)",
            FilamentBundle => "Filament bundle(.orca_filament)",
            Printers => "Printer presets(.zip)",
            Filaments => "Filament presets(.zip)",
            Processes => "Process presets(.zip)",
        }
    }
    fn about(self) -> &'static str {
        match self {
            PrinterBundle => {
                "Printer and all the filament and process presets that belongs to the printer.\nCan be shared with others."
            }
            FilamentBundle => "User's filament preset set.\nCan be shared with others.",
            _ => "",
        }
    }
    fn names(self) -> &'static str {
        match self {
            PrinterBundle | Printers => "User presets",
            FilamentBundle => "Only display the filament names with changes to filament presets.",
            Filaments => {
                "Only the filament names with user filament presets will be displayed,\nand all user filament presets in each filament name you select will be exported as a ZIP archive."
            }
            Processes => {
                "Only printer names with changed process presets will be displayed,\nand all user process presets in each printer name you select will be exported as a ZIP archive."
            }
        }
    }
}
pub struct Export {
    choice: Option<Choice>,
    with_bed: bool,
    names: BTreeSet<String>,
    data: Exports,
}
impl Export {
    fn offered(&self, choice: Choice) -> Vec<&String> {
        match choice {
            PrinterBundle | Printers => self.data.printers.keys().collect(),
            FilamentBundle | Filaments => self.data.filaments.keys().collect(),
            Processes => self.data.processes.keys().collect(),
        }
    }
    /// Writes to a folder, or to `file` for the archives.
    fn write(&self, b: &PresetBundle, user: &Path, target: &Path) -> std::result::Result<(), Failure> {
        let clock = chrono::Local::now().format("%Y%m%d%H%M%S").to_string();
        let kind = match self.choice.ok_or(Failure::Start)? {
            PrinterBundle => {
                return self.data.printer_bundles(b, user, &self.names, target, self.with_bed, &clock);
            }
            FilamentBundle => return self.data.filament_bundles(b, user, &self.names, target, &clock),
            Printers => Kind::Machine,
            Filaments => Kind::Filament,
            Processes => Kind::Process,
        };
        self.data.zip(b, user, kind, &self.names, target)
    }
}
pub struct Bundles {
    list: Vec<Bundle>,
    selected: usize,
}
pub enum Share {
    Export(Export),
    /// The archive exists already.
    Rebuild(Export, PathBuf),
    /// An import that waits for the answer about the last name.
    Import(Vec<PathBuf>, Vec<Overwrite>, String),
    Bundles(Bundles),
    Delete(Bundles),
    /// A message with its title and what comes back afterwards.
    Notice(String, String, Option<Box<Share>>),
}

const FILTER: &str = "*.json *.zip *.orca_printer *.orca_bundle *.orca_filament";

impl App {
    pub fn import_configs(&mut self) {
        match dialog::Chooser::new(self.tr("Select profile to load:"))
            .at([self.desktop.last_folder()])
            .kind("Config files")
            .pick_many(FILTER)
        {
            Ok(files) if files.is_empty() => {}
            Ok(files) => self.import_presets(files, vec![]),
            Err(e) => self.message = e,
        }
    }
    /// Asks about every preset that exists before anything is written.
    pub(super) fn import_presets(&mut self, files: Vec<PathBuf>, answers: Vec<Overwrite>) {
        let Some(b) = &mut self.settings.bundle else { return };
        let run = |b: &mut PresetBundle, user: Option<&Path>| {
            let mut given = answers.iter().copied();
            let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
            b.import_files(&files, user, &mut |_| given.next(), &mut context)
        };
        let mut copy = PresetBundle {
            printers: b.printers.clone(),
            filaments: b.filaments.clone(),
            prints: b.prints.clone(),
            ..Default::default()
        };
        let result = match run(&mut copy, None) {
            Ok(Imported::Done { .. }) => run(b, Some(&self.settings.profiles.user)),
            other => other,
        };
        let imported = match result {
            Ok(Imported::Exists(name)) => {
                self.settings.profiles.tools.share = Some(Share::Import(files, answers, name));
                return;
            }
            Ok(Imported::Done { presets, skipped }) => {
                skipped.iter().for_each(|reason| self.desktop.log(&format!("Not imported: {reason}")));
                presets
            }
            Err(e) => {
                self.message = e.to_string();
                return;
            }
        };
        // PresetBundle::load_preset(select=false) replaces the stored preset only.
        // Keep the edited copy, including any changes made before the import.
        if let Err(e) = self.refresh_profiles() {
            self.message = e.to_string();
        }
        let n = imported.len() as u32;
        let mut text = self
            .cat
            .plural(
                "There is %d config imported. (Only non-system and compatible configs)",
                "There are %d configs imported. (Only non-system and compatible configs)",
                n,
            )
            .replace("%d", &n.to_string());
        if imported.is_empty() {
            text +=
                &self.tr("\nHint: Make sure you have added the corresponding printer before importing the configs.");
        }
        self.settings.profiles.tools.share = Some(Share::Notice(self.tr("Import result"), text, None));
    }
    pub fn export_bundle(&mut self) {
        let Some(b) = &self.settings.bundle else { return };
        let data = Exports::new(b, crate::guide::is_installed(&self.desktop));
        let export = Export { choice: None, with_bed: true, names: BTreeSet::new(), data };
        self.settings.profiles.tools.share = Some(Share::Export(export));
    }
    pub fn open_bundles(&mut self) {
        let Some(b) = &self.settings.bundle else { return };
        let list = b.bundles(&self.settings.profiles.user);
        self.settings.profiles.tools.share = Some(Share::Bundles(Bundles { list, selected: 0 }));
    }
    fn info(&self) -> String {
        format!("Orca Slicer - {}", self.tr("Info"))
    }
    /// Asks for the folder and writes there.
    fn export_to(&mut self, export: Export) -> Share {
        if export.names.is_empty() {
            let text = self.tr("Please select at least one printer or filament.");
            return Share::Notice(self.info(), text, Some(Box::new(Share::Export(export))));
        }
        let folder = match dialog::Chooser::new(self.tr("Choose a directory")).folder() {
            Ok(Some(folder)) => folder,
            Ok(None) => return Share::Export(export),
            Err(e) => return Share::Notice(self.info(), e, Some(Box::new(Share::Export(export)))),
        };
        let archive = match export.choice {
            Some(Printers) => folder.join("Printer presets.zip"),
            Some(Filaments) => folder.join("Filament presets.zip"),
            Some(Processes) => folder.join("Process presets.zip"),
            _ => return self.write_export(export, &folder),
        };
        if archive.exists() { Share::Rebuild(export, archive) } else { self.write_export(export, &archive) }
    }
    fn write_export(&mut self, export: Export, target: &Path) -> Share {
        let Some(b) = &self.settings.bundle else { return Share::Export(export) };
        match export.write(b, &self.settings.profiles.user, target) {
            Ok(()) => Share::Notice(self.info(), self.tr("Export successful"), None),
            Err(e) => Share::Notice(self.info(), self.tr(e.text()), Some(Box::new(Share::Export(export)))),
        }
    }
    fn export_form(&self, ui: &mut Ui, e: &mut Export) -> Option<bool> {
        ui.add_space(6.);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            let (label, _) = ui.allocate_exact_size(vec2(120., 20.), Sense::hover());
            let font = FontId::proportional(look::TEXT);
            let ink = ui.visuals().text_color();
            ui.painter().text(label.left_center(), Align2::LEFT_CENTER, self.tr("Presets"), font, ink);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 9.;
                for choice in [PrinterBundle, FilamentBundle, Printers, Filaments, Processes] {
                    if crate::controls::radio(ui, e.choice == Some(choice), self.tr(choice.text())).clicked() {
                        e.choice = Some(choice);
                        e.names.clear();
                    }
                    if !choice.about().is_empty() {
                        ui.horizontal_top(|ui| {
                            ui.add_space(21.);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 4.;
                                let about = RichText::new(self.tr(choice.about())).size(look::TEXT * 12. / 14.);
                                ui.add(Label::new(about.weak().line_height(Some(15.))).wrap());
                                if choice == PrinterBundle {
                                    let label = self.tr("Include custom bed texture and model");
                                    let label = RichText::new(label).size(look::TEXT * 12. / 14.);
                                    let on = e.choice == Some(PrinterBundle);
                                    ui.add_enabled(on, Checkbox::new(&mut e.with_bed, label));
                                }
                            });
                        });
                    }
                }
            });
        });
        ui.add_space(24.);
        let title = e.choice.map_or("Please select a preset type you want to export", Choice::names);
        ui.label(self.tr(title));
        let offered: Vec<_> = e.choice.map(|c| e.offered(c)).unwrap_or_default().into_iter().cloned().collect();
        ScrollArea::vertical().max_height(260.).show(ui, |ui| {
            Grid::new("export names").num_columns(3).show(ui, |ui| {
                for (i, name) in offered.iter().enumerate() {
                    let mut on = e.names.contains(name);
                    if crate::controls::tick(ui, &mut on, name).changed() {
                        if on {
                            e.names.insert(name.clone());
                        } else {
                            e.names.remove(name);
                        }
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        });
        ui.add_space(24.);
        confirmation_buttons(ui, &self.tr("OK"), &self.tr("Cancel"))
    }
    fn bundle_form(&self, ui: &mut Ui, w: &mut Bundles) -> Option<Action> {
        let mut action = None;
        if ui.button(self.tr("Refresh")).clicked() {
            action = Some(Action::Refresh);
        }
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            ScrollArea::vertical().id_salt("bundles").max_height(230.).min_scrolled_height(230.).show(ui, |ui| {
                Grid::new("bundles").num_columns(4).min_col_width(110.).striped(true).show(ui, |ui| {
                    for title in ["Name", "Type", "Version", "Update"] {
                        ui.strong(self.tr(title));
                    }
                    ui.end_row();
                    for (i, bundle) in w.list.iter().enumerate() {
                        let row = ui.selectable_label(w.selected == i, &bundle.name).tip(&bundle.name);
                        if row.clicked() || row.secondary_clicked() {
                            w.selected = i;
                        }
                        row.context_menu(|ui| {
                            if ui.button(self.tr("Show in folder")).clicked() {
                                action = Some(Action::Show(i));
                                ui.close();
                            }
                            // Only the cloud can end a subscription.
                            if !bundle.subscribed && ui.button(self.tr("Delete bundle")).clicked() {
                                action = Some(Action::Delete);
                                ui.close();
                            }
                        });
                        ui.label(self.tr(if bundle.subscribed { "Subscribed" } else { "Local" }));
                        ui.label(&bundle.version);
                        ui.add_enabled(false, Button::new(self.tr("Update")));
                        ui.end_row();
                    }
                });
            });
        });
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            ScrollArea::vertical().id_salt("presets").max_height(150.).min_scrolled_height(150.).show(ui, |ui| {
                Grid::new("bundle presets").num_columns(2).min_col_width(220.).striped(true).show(ui, |ui| {
                    ui.strong(self.tr("Name"));
                    ui.strong(self.tr("Type"));
                    ui.end_row();
                    for (kind, name) in w.list.get(w.selected).iter().flat_map(|bundle| &bundle.presets) {
                        ui.label(name);
                        ui.label(self.tr(kind_name(*kind)));
                        ui.end_row();
                    }
                });
            });
        });
        if ui.button(self.tr("Close")).clicked() {
            action = Some(Action::Close);
        }
        action
    }
    /// The windows of this file. Each returns what is open afterwards.
    pub fn share_dialogs(&mut self, ctx: &Context) {
        let Some(mut share) = self.settings.profiles.tools.share.take() else { return };
        let mut next = None;
        let mut answer = None;
        let mut action = None;
        let modal = Modal::new(Id::new("preset sharing")).show(ctx, |ui| match &mut share {
            Share::Export(e) => {
                ui.set_width(540.);
                crate::controls::title(ui, self.tr("Export Preset Bundle"));
                answer = self.export_form(ui, e).map(usize::from);
            }
            Share::Rebuild(_, file) => {
                ui.set_width(480.);
                crate::controls::title(ui, self.info());
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                ui.label(self.tr(REBUILD).replace("%s", &name));
                answer = self.buttons(ui, &["Yes", "No"]);
            }
            Share::Import(_, _, name) => {
                ui.set_width(480.);
                crate::controls::title(ui, self.tr("Overwrite config"));
                let question = "A config exists with the same name: %s. Do you want to overwrite it?";
                ui.label(self.tr(question).replace("%s", name));
                answer = self.buttons(ui, &["Yes", "No", "Yes to All", "No to All"]);
            }
            Share::Bundles(w) => {
                ui.set_width(640.);
                crate::controls::title(ui, self.tr("Preset Bundle"));
                ui.separator();
                action = self.bundle_form(ui, w);
            }
            Share::Delete(_) => {
                crate::controls::title(ui, self.tr("Delete Bundle"));
                ui.label(self.tr("Delete selected bundle from folder and all presets loaded from it?"));
                answer = self.buttons(ui, &["Yes", "No"]);
            }
            Share::Notice(title, text, _) => {
                ui.set_width(420.);
                crate::controls::title(ui, title.as_str());
                ui.label(text.as_str());
                answer = self.buttons(ui, &["OK"]);
            }
        });
        let closed = modal.should_close();
        match share {
            Share::Export(e) => match answer {
                Some(1) => next = Some(self.export_to(e)),
                Some(_) => {}
                None if closed => {}
                None => next = Some(Share::Export(e)),
            },
            Share::Rebuild(e, file) => match answer {
                Some(0) => next = Some(self.write_export(e, &file)),
                Some(1) => {
                    let name = file.file_stem().unwrap_or_default().to_string_lossy();
                    let time = chrono::Local::now().format("%Y_%m_%d_%H_%M_%S");
                    next = Some(self.write_export(e, &file.with_file_name(format!("{name} {time}.zip"))));
                }
                _ if closed => next = Some(Share::Export(e)),
                _ => next = Some(Share::Rebuild(e, file)),
            },
            Share::Import(files, mut answers, name) => match answer.or(closed.then_some(1)) {
                Some(i) => {
                    answers.push([Overwrite::Yes, Overwrite::No, Overwrite::YesToAll, Overwrite::NoToAll][i]);
                    // This may ask about the next preset.
                    return self.import_presets(files, answers);
                }
                None => next = Some(Share::Import(files, answers, name)),
            },
            Share::Bundles(w) => match action {
                Some(Action::Close) => {}
                Some(Action::Refresh) => return self.open_bundles(),
                Some(Action::Delete) => next = Some(Share::Delete(w)),
                Some(Action::Show(i)) => {
                    let result = if w.list[i].folder.is_dir() {
                        crate::pages::open_path(&w.list[i].folder).map_err(|_| "Failed to open folder.")
                    } else {
                        Err("Bundle folder does not exist.")
                    };
                    next = Some(match result {
                        Ok(()) => Share::Bundles(w),
                        Err(e) => Share::Notice(self.tr("Open Folder"), self.tr(e), Some(Box::new(Share::Bundles(w)))),
                    });
                }
                None if closed => {}
                None => next = Some(Share::Bundles(w)),
            },
            Share::Delete(w) => match answer {
                Some(0) => {
                    let result = match (&mut self.settings.bundle, w.list.get(w.selected)) {
                        (Some(b), Some(bundle)) => b.delete_bundle(bundle),
                        _ => Ok(()),
                    };
                    if let Err(e) = result.and_then(|_| self.refresh_profiles()) {
                        self.desktop.log(&format!("Bundle not deleted: {e}"));
                        let text = self.tr("Failed to remove bundle.");
                        next = Some(Share::Notice(self.tr("Remove Bundle"), text, Some(Box::new(Share::Bundles(w)))));
                    } else {
                        return self.open_bundles();
                    }
                }
                Some(_) => next = Some(Share::Bundles(w)),
                None if closed => next = Some(Share::Bundles(w)),
                None => next = Some(Share::Delete(w)),
            },
            Share::Notice(title, text, back) => {
                next = if answer.is_some() || closed {
                    back.map(|back| *back)
                } else {
                    Some(Share::Notice(title, text, back))
                }
            }
        }
        self.settings.profiles.tools.share = next;
    }
    /// The number of the button that was clicked.
    fn buttons(&self, ui: &mut Ui, names: &[&str]) -> Option<usize> {
        crate::controls::answers(ui, |ui| {
            let mut clicked = None;
            for (i, name) in names.iter().enumerate() {
                let text = self.tr(name);
                let button = match i {
                    0 => crate::controls::main(ui, true, text),
                    _ => crate::controls::other(ui, true, text),
                };
                if button.clicked() {
                    clicked = Some(i);
                }
            }
            clicked
        })
    }
}
enum Action {
    Refresh,
    Show(usize),
    Delete,
    Close,
}
const REBUILD: &str = "The '%s' folder already exists in the current directory. Do you want to clear it and rebuild it?\nIf not, a time suffix will be added, and you can modify the name after creation.";
