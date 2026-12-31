//! TroubleshootDialog.cpp, reached through MainFrame's Help menu.
use super::*;
use chrono::Local;
use std::{fs, io};

mod data;
mod migrate;
mod network;

const TITLE: &str = "Troubleshoot Center";
const DIAGNOSE: &str = "We need information for diagnosing source of the issue. Check wiki page for detailed guide.";
const PACK: &str = "Pack button collects project file and logs of current session onto a ZIP archive.";
const VISUALS: &str =
    "Any additional visual examples like images or screen recordings might be helpful while reporting the issue.";
const NO_PROJECT: &str = "No project file on current session. Only logs will be included to package";
const UNSAVED: &str = "The current project has unsaved changes. Would you like to save before continuing?";
const REVIEW: &str = "Select NO to close dialog and review project.";
const RESTART: &str = "Restart Required";
const INSTANCES: &str = "Please make sure any instances of OrcaSlicer are not running";
const CONTINUE: &str = "Do you want to continue?";
const EXPORT_FAILURE: &str = "Export failed\nPlease check write permissions or file in use by another application";

#[derive(Default)]
pub struct Help {
    center: bool,
    hidden: bool,
    system: Option<data::System>,
    summary: Option<data::ProfileOverview>,
    pending: Option<Prompt>,
    migrate: Option<migrate::Migrate>,
    network: Option<network::NetworkTest>,
    storage: (usize, u64),
    pub close_preview: Option<String>,
    pub update: Option<Result<Option<orca_cloud::ReleaseOffer>, ()>>,
}

#[derive(Clone, Copy)]
enum Prompt {
    Save(Action),
    Restart,
    LogsOnly,
    Notice(&'static str),
}

#[derive(Clone, Copy)]
enum Action {
    Session,
    Profiles,
    Clean,
    Logs,
    Clear,
}

impl App {
    pub fn help_menu(&mut self, ui: &mut Ui) {
        if self.menu_item(ui, "Migrate Filament Presets", "", "", true) {
            self.check_filament_migration(true);
            ui.close();
        }
        frame::menu_separator(ui);
        if self.menu_item(ui, TITLE, "", "", true) {
            self.open_troubleshoot(ui.ctx());
            ui.close();
        }
        if self.menu_item(ui, "Open Network Test", "", "", true) {
            self.open_network_test();
            ui.close();
        }
        if self.menu_item(ui, "Benchmark 3D Scene", "", "", true) {
            self.start_benchmark();
            ui.close();
        }
    }
    pub fn open_network_test(&mut self) {
        self.help.network = Some(network::NetworkTest::new());
    }
    pub fn open_troubleshoot(&mut self, ctx: &Context) {
        self.help.center = true;
        self.help.hidden = false;
        self.help.system = Some(data::System::collect(&self.desktop.system, ctx));
        self.refresh_log_storage();
        self.help.summary =
            Some(data::ProfileOverview::new(self.settings.bundle.as_ref(), &self.desktop.config.settings));
    }

    fn refresh_log_storage(&mut self) {
        self.help.storage = self.data_dir().map_or((0, 0), |dir| data::log_storage(&dir.join("log")));
    }

    pub(crate) fn data_dir(&self) -> Option<&Path> {
        self.desktop.path.as_deref().and_then(Path::parent)
    }

    pub fn help_dialogs(&mut self, ctx: &Context) {
        self.close_preview_dialog(ctx);
        self.release_dialog(ctx);
        self.network_test(ctx);
        self.migrate_dialog(ctx);
        if !self.help.center {
            return;
        }
        let Some(summary) = self.help.summary.take() else { return };
        let logo = self.icon(if self.dark { "OrcaSlicer_horizontal_dark" } else { "OrcaSlicer_horizontal_light" });
        let mut action = None;
        let mut open = true;
        let mut hidden = self.help.hidden;
        Window::new(self.tr(TITLE))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(760.);
                ui.columns(2, |cols| {
                    cols[0].vertical_centered(|ui| {
                        if let Some(logo) = logo {
                            ui.add(logo.fit_to_exact_size(vec2(285., 64.)));
                        }
                        ui.separator();
                        ui.heading(env!("CARGO_PKG_VERSION"));
                        if let Some(hash) = option_env!("ORCA_BUILD_COMMIT").filter(|hash| {
                            (7..=40).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit())
                        }) {
                            ui.hyperlink_to(hash, format!("https://github.com/OrcaSlicer/OrcaSlicer/commit/{hash}"));
                        }
                        if let Some(system) = &self.help.system {
                            ui.add_space(10.);
                            if hidden {
                                ui.label(data::os_name());
                            } else {
                                for line in &system.details {
                                    ui.label(line);
                                }
                            }
                            ui.add_space(10.);
                            ui.horizontal(|ui| {
                                if ui.button(self.tr(if hidden { "Show" } else { "Hide" })).clicked() {
                                    hidden = !hidden;
                                }
                                if ui.button(self.tr("Copy")).clicked() {
                                    ctx.copy_text(system.clipboard());
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.hyperlink_to(
                                self.tr("Wiki Guide"),
                                "https://www.orcaslicer.com/wiki/troubleshoot_center",
                            );
                            ui.hyperlink_to(self.tr("Video Guide"), "https://www.youtube.com/watch?v=CFzt8W7OCx0");
                        });
                    });
                    cols[1].heading(self.tr("Information"));
                    for paragraph in [DIAGNOSE, PACK, VISUALS] {
                        cols[1].label(self.tr(paragraph));
                    }
                    cols[1].horizontal(|ui| {
                        if let Some(system) = &self.help.system {
                            ui.hyperlink_to(self.tr("Report issue"), system.issue().as_str());
                        }
                        if ui.button(format!("{}...", self.tr("Pack"))).clicked() {
                            action = Some(Action::Session);
                        }
                    });
                    cols[1].separator();
                    cols[1].heading(self.tr("Profiles"));
                    cols[1].horizontal(|ui| {
                        ui.label(self.tr("Clean system profiles cache"));
                        if ui.button(self.tr("Clean")).clicked() {
                            action = Some(Action::Clean);
                        }
                    });
                    cols[1].horizontal(|ui| {
                        ui.label(self.tr("Loaded profiles overview"));
                        if ui.button(format!("{}...", self.tr("Export"))).clicked() {
                            action = Some(Action::Profiles);
                        }
                    });
                    Grid::new("troubleshoot-profiles").show(&mut cols[1], |ui| {
                        ui.label("");
                        for label in ["Active", "System", "User"] {
                            ui.strong(self.tr(label));
                        }
                        ui.end_row();
                        for (label, [active, system, user]) in
                            ["Printers", "Filaments", "Processes"].into_iter().zip(summary.counts)
                        {
                            ui.label(self.tr(label));
                            for count in [active, system, user] {
                                ui.label(count.to_string());
                            }
                            ui.end_row();
                        }
                    });
                    cols[1].separator();
                    cols[1].heading(self.tr("More"));
                    cols[1].horizontal(|ui| {
                        ui.label(self.tr("Configurations folder"));
                        if ui.button(format!("{}...", self.tr("Browse"))).clicked()
                            && let Some(dir) = self.data_dir()
                            && let Ok(url) = url::Url::from_directory_path(dir)
                        {
                            ctx.open_url(OpenUrl::same_tab(url.as_str()));
                        }
                    });
                    cols[1].horizontal(|ui| {
                        ui.label(self.tr("Log level"));
                        let level = self.desktop.text("log_severity_level");
                        let level = if level.is_empty() { "info" } else { level };
                        let mut select = level;
                        ComboBox::from_id_salt("troubleshoot-severity").selected_text(self.tr(level)).show_ui(
                            ui,
                            |ui| {
                                for option in ["fatal", "error", "warning", "info", "debug", "trace"] {
                                    crate::controls::row_value(ui, &mut select, option, self.tr(option));
                                }
                            },
                        );
                        if select != level {
                            self.desktop.config.settings["app"]["log_severity_level"] = select.into();
                            self.desktop.dirty = true;
                        }
                    });
                    cols[1].horizontal(|ui| {
                        ui.label(self.tr("Stored logs"));
                        if ui.button(format!("{}...", self.tr("Pack"))).clicked() {
                            action = Some(Action::Logs);
                        }
                    });
                    cols[1].horizontal(|ui| {
                        ui.label(data::storage_label(self.help.storage));
                        if ui.button(self.tr("Clear")).clicked() {
                            action = Some(Action::Clear);
                        }
                    });
                });
            });
        self.help.hidden = hidden;
        self.help.center = open;
        if let Some(action) = action {
            match action {
                Action::Session if self.files.project.is_none() => self.help.pending = Some(Prompt::LogsOnly),
                Action::Clean | Action::Session if self.dirty() => self.help.pending = Some(Prompt::Save(action)),
                Action::Clean => self.help.pending = Some(Prompt::Restart),
                Action::Clear => {
                    if let Some(dir) = self.data_dir()
                        && data::clear_logs(&dir.join("log"), &self.desktop.session_logs()).is_err()
                    {
                        self.help.pending = Some(Prompt::Notice("Failed to clear logs"));
                    }
                    self.refresh_log_storage();
                }
                _ => self.export_help(action, &summary),
            }
        }
        self.help_prompt(ctx, &summary);
        self.help.summary = Some(summary);
    }

    fn help_prompt(&mut self, ctx: &Context, summary: &data::ProfileOverview) {
        let Some(prompt) = self.help.pending.take() else { return };
        let mut answer = None;
        let mut cancel = false;
        let modal = release_dialogs::message_dialog(ctx, "troubleshoot-confirm", 380.).show(ctx, |ui| {
            ui.set_width(360.);
            match prompt {
                Prompt::Save(_) => {
                    crate::controls::title(ui, format!("Orca Slicer - {}", self.tr("Save")));
                    ui.label(self.tr(UNSAVED));
                    ui.label(self.tr(REVIEW));
                    let buttons = [(&*self.tr("Yes"), true), (&*self.tr("No"), true), (&*self.tr("Cancel"), true)];
                    if let Some(choice) = release_dialogs::dialog_buttons(ui, &buttons, 0) {
                        answer = Some(choice == 0);
                        cancel = choice == 2;
                    }
                }
                Prompt::Restart => {
                    crate::controls::title(ui, self.tr(RESTART));
                    ui.label(self.tr(INSTANCES));
                    ui.label(self.tr(CONTINUE));
                    answer = release_dialogs::confirmation_buttons(ui, &self.tr("OK"), &self.tr("Cancel"));
                }
                Prompt::LogsOnly | Prompt::Notice(_) => {
                    let text = match prompt {
                        Prompt::Notice(text) => text,
                        _ => NO_PROJECT,
                    };
                    crate::controls::title(ui, "OrcaSlicer");
                    ui.label(self.tr(text));
                    if release_dialogs::dialog_buttons(ui, &[(&self.tr("OK"), true)], 0).is_some() {
                        answer = Some(true);
                    }
                }
            }
        });
        if let Some(yes) = answer {
            match prompt {
                Prompt::Save(action) if yes => match self.save_file("save_project") {
                    Ok(true) if matches!(action, Action::Clean) => self.help.pending = Some(Prompt::Restart),
                    Ok(true) => self.export_help(action, summary),
                    Ok(false) => (),
                    Err(_) => self.help.pending = Some(Prompt::Notice(EXPORT_FAILURE)),
                },
                Prompt::Save(_) if !cancel => self.help.center = false,
                Prompt::Restart if yes => {
                    if self
                        .data_dir()
                        .is_some_and(|dir| data::rebuild_cache(dir, &self.root, &self.desktop.config.settings).is_ok())
                    {
                        self.help.pending = Some(Prompt::Notice("Restart Required"));
                    } else {
                        self.help.pending = Some(Prompt::Notice("Failed to delete system folder..."));
                    }
                }
                Prompt::LogsOnly if yes => self.export_help(Action::Session, summary),
                _ => (),
            }
        } else if !modal.should_close() {
            self.help.pending = Some(prompt);
        }
    }

    fn export_help(&mut self, action: Action, summary: &data::ProfileOverview) {
        let result = (|| -> Result<bool, String> {
            if matches!(action, Action::Profiles) {
                let Some(path) = dialog::save("ProfilesOverview.json", "json")? else { return Ok(false) };
                let bytes = summary.bytes().map_err(|e| e.to_string())?;
                files::replace(&path, &bytes)?;
            } else {
                let timestamp = Local::now().format("%Y%m%d_%H%M");
                let (prefix, root, sources) = if matches!(action, Action::Logs) {
                    let dir = self.data_dir().ok_or("Missing data directory")?;
                    ("OrcaSlicer_Logs", Some(dir), data::log_sources(&dir.join("log")).map_err(|e| e.to_string())?)
                } else {
                    let mut sources = self.desktop.session_logs();
                    if let Some(project) = &self.files.project {
                        sources.push(project.clone());
                    }
                    ("OrcaSlicer_PackedDebugInfo", None, sources)
                };
                let Some(path) = dialog::save(&format!("{prefix}_{timestamp}.zip"), "zip")? else { return Ok(false) };
                data::write_zip(&path, root, &sources).map_err(|e| e.to_string())?;
            }
            Ok(true)
        })();
        self.help.pending = match result {
            Ok(false) => None,
            Ok(true) => Some(Prompt::Notice("Export successful")),
            Err(_) => Some(Prompt::Notice(EXPORT_FAILURE)),
        };
    }
}

#[test]
fn troubleshoot_reference_strings() {
    let reference = include_str!("help/reference.tsv");
    for text in [TITLE, DIAGNOSE, PACK, VISUALS, NO_PROJECT] {
        assert!(reference.lines().any(|line| line.ends_with(text)), "{text}");
    }
}
