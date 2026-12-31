//! GUI_App::check_legacy_user_filament_presets.
use super::*;
use orca_presets::{LegacyFilament, legacy_printers};

const TITLE: &str = "Migrate Filament Presets";
const QUESTION: &str = "OrcaSlicer 2.5.0 restructured many system filament presets to fix incorrect profiles and prepare for future features. As a result, the presets below no longer show on some printers they were made for. Sorry for the trouble; this is a one-time fix.\n\nAdd those printers back to your presets now? Your presets are backed up first. You can also do this later from Help > Migrate Filament Presets.";
const DONE: &str = "Your filament presets were migrated. Select them again in the filament list where you used them.\n\nA backup of your presets was saved to:\n%1%";
const LOCKED: &str = "The user presets folder could not be locked, so nothing was migrated. Another OrcaSlicer instance may be saving presets; try again later from Help > Migrate Filament Presets.";
const FAILED: &str = "Your filament presets could not be migrated. A backup of your presets was saved to:\n%1%";
const REMIND: &str = "legacy_user_filament_presets_dont_remind";

pub enum Migrate {
    Ask { found: Vec<LegacyFilament>, text: String, by_user: bool, silence: bool },
    Tell(String),
}

impl App {
    pub fn check_filament_migration(&mut self, by_user: bool) {
        if self.help.migrate.is_some() || !by_user && self.desktop.flag(REMIND) {
            return;
        }
        let Some(b) = &self.settings.bundle else { return };
        let found =
            b.filaments.legacy_filaments(&self.settings.profiles.user.join("filament"), &legacy_printers(&self.root));
        if found.is_empty() {
            if by_user {
                let text = "All your filament presets are available on the printers they were made for.";
                self.help.migrate = Some(Migrate::Tell(self.tr(text)));
            }
            return;
        }
        let mut text = String::new();
        for f in &found {
            let line = self.tr("%1% (based on %2%)").replace("%1%", &f.preset).replace("%2%", &f.parent);
            text.push_str(&format!("{line}\n"));
            for printer in &f.printers {
                text.push_str(&format!("    {printer}\n"));
            }
        }
        self.help.migrate = Some(Migrate::Ask { found, text, by_user, silence: false });
    }
    /// The text that tells how the migration went.
    fn migrate_filaments(&mut self, found: &[LegacyFilament]) -> String {
        let result = (|| {
            let data = self.settings.profiles.data.clone().ok_or("Missing user data directory")?;
            let dir = self.settings.profiles.user.join("filament");
            let time = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
            self.settings.bundle.as_mut().ok_or("No presets")?.migrate_filaments(&data, &dir, &time, found)
        })();
        let m = match result {
            Ok(m) => m,
            Err(e) => {
                self.desktop.record("error", &format!("Filament preset migration failed: {e}"));
                return self.tr("Your presets could not be backed up, so they were not migrated.");
            }
        };
        let backup = m.backup.display().to_string();
        if !m.locked {
            return self.tr(LOCKED);
        }
        if m.failed.len() == found.len() {
            return self.tr(FAILED).replace("%1%", &backup);
        }
        if let Err(e) = self.refresh_profiles() {
            self.message = e.to_string();
        }
        let mut text = self.tr(DONE).replace("%1%", &backup);
        if !m.failed.is_empty() {
            text.push_str(&format!("\n\n{}", self.tr("These presets could not be migrated:")));
            for name in m.failed {
                text.push_str(&format!("\n{name}"));
            }
        }
        text
    }
    pub fn migrate_dialog(&mut self, ctx: &Context) {
        let Some(mut dialog) = self.help.migrate.take() else { return };
        let mut answer = None;
        let modal = Modal::new(Id::new("migrate filaments")).show(ctx, |ui| {
            ui.set_max_width(560.);
            crate::controls::title(ui, self.tr(TITLE));
            match &mut dialog {
                Migrate::Tell(text) => {
                    ui.label(&*text);
                    answer = ui.button(self.tr("OK")).clicked().then_some(false);
                }
                Migrate::Ask { text, by_user, silence, .. } => {
                    ui.label(self.tr(QUESTION));
                    ScrollArea::vertical().max_height(300.).show(ui, |ui| ui.label(&*text));
                    if !*by_user {
                        crate::controls::tick(ui, silence, self.tr("Don't remind me again"));
                    }
                    crate::controls::answers(ui, |ui| {
                        for (label, yes) in [("Yes", true), ("No", false)] {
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
                }
            }
        });
        if modal.should_close() {
            answer = answer.or(Some(false));
        }
        let Some(yes) = answer else {
            self.help.migrate = Some(dialog);
            return;
        };
        if let Migrate::Ask { found, silence, .. } = dialog {
            if silence {
                self.desktop.config.settings["app"][REMIND] = true.into();
                self.desktop.dirty = true;
            }
            if yes {
                self.help.migrate = Some(Migrate::Tell(self.migrate_filaments(&found)));
            }
        }
    }
}
