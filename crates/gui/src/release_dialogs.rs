//! ReleaseNote.cpp and GUI_App.cpp application update dialogs.
use super::*;

pub fn confirmation_buttons(ui: &mut Ui, confirm: &str, cancel: &str) -> Option<bool> {
    ui.horizontal(|ui| {
        if ui.button(confirm).clicked() {
            Some(true)
        } else if ui.button(cancel).clicked() {
            Some(false)
        } else {
            None
        }
    })
    .inner
}

const UPDATE_TITLE: &str = "New version of Orca Slicer";
const DOWNLOAD_PROMPT: &str = "Click to download new version in default browser: %s";
const NEW_PROJECT: &str = "%s will be closed before creating a new model. Do you want to continue?";
const STOP_PRINT: &str = "Are you sure you want to stop this print?";
const CURRENT: &str = "This is the newest version.";

fn public_url(text: &str) -> Option<url::Url> {
    let url = url::Url::parse(text).ok()?;
    (url.scheme() == "https"
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none())
    .then_some(url)
}

fn notes(ui: &mut Ui, body: &str) {
    ScrollArea::vertical().max_height(420.).show(ui, |ui| {
        ui.set_min_height(250.);
        for line in body.lines() {
            if let Some(heading) = line.trim_start_matches('#').strip_prefix(' ').filter(|_| line.starts_with('#')) {
                ui.heading(heading);
            } else if let Some((label, link)) = line
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(')'))
                .and_then(|s| s.split_once("]("))
                .and_then(|(label, link)| public_url(link).map(|url| (label, url)))
            {
                ui.hyperlink_to(label, link.as_str());
            } else {
                ui.label(line);
            }
        }
    });
}

impl App {
    pub fn confirm_new_project(&mut self, ctx: &Context) {
        if let Some(filename) = self.preview.external_name() {
            self.help.close_preview = Some(filename);
        } else {
            self.request(files::Next::New, ctx);
        }
    }

    pub fn close_preview_dialog(&mut self, ctx: &Context) {
        let Some(filename) = self.help.close_preview.take() else { return };
        let response = Modal::new(Id::new("close-gcode-preview")).show(ctx, |ui| {
            ui.set_width(360.);
            ui.heading(self.tr("Warning"));
            ui.label(self.tr(NEW_PROJECT).replace("%s", &filename));
            confirmation_buttons(ui, &self.tr("Yes"), &self.tr("No"))
        });
        match response.inner {
            Some(true) => self.request(files::Next::New, ctx),
            None if !response.should_close() => self.help.close_preview = Some(filename),
            _ => (),
        }
    }

    pub fn release_dialog(&mut self, ctx: &Context) {
        let Some(result) = self.help.update.take() else { return };
        let mut dismiss = false;
        match &result {
            Ok(Some(update)) => {
                let mut stable = self.desktop.flag("check_stable_update_only");
                let heading = self.tr(DOWNLOAD_PROMPT).replace("%s", &update.version);
                let url = public_url(&update.url);
                let logo = self.icon("OrcaSlicer");
                let response = Modal::new(Id::new("application-release")).show(ctx, |ui| {
                    ui.set_width(640.);
                    ui.heading(self.tr(UPDATE_TITLE));
                    ui.horizontal(|ui| {
                        if let Some(logo) = logo {
                            ui.add(logo.fit_to_exact_size(Vec2::splat(64.)));
                        }
                        ui.vertical(|ui| {
                            ui.strong(heading);
                            if let Some(url) = &url
                                && ui.link(self.tr("Check on GitHub")).clicked()
                            {
                                ctx.open_url(OpenUrl::new_tab(url.as_str()));
                                dismiss = true;
                            }
                        });
                    });
                    ui.separator();
                    notes(ui, &update.description);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut stable, self.tr("Check for stable updates only"));
                        if ui.add_enabled(url.is_some(), Button::new(self.tr("Download"))).clicked()
                            && let Some(url) = &url
                        {
                            ctx.open_url(OpenUrl::new_tab(url.as_str()));
                            dismiss = true;
                        }
                        dismiss |= ui.button(self.tr("Cancel")).clicked();
                    });
                });
                dismiss |= response.should_close();
                if stable != self.desktop.flag("check_stable_update_only") {
                    self.desktop.config.settings["app"]["check_stable_update_only"] = stable.into();
                    self.desktop.dirty = true;
                }
            }
            other => {
                let text = if other.is_ok() { CURRENT } else { "Application version check failed" };
                let response = Modal::new(Id::new("release-status")).show(ctx, |ui| {
                    ui.heading(self.tr("Info"));
                    ui.label(self.tr(text));
                    dismiss = ui.button(self.tr("OK")).clicked();
                });
                dismiss |= response.should_close();
            }
        }
        if !dismiss {
            self.help.update = Some(result);
        }
    }
}

#[test]
fn release_reference_strings_and_links() {
    let fixture = include_str!("help/reference.tsv");
    for text in [UPDATE_TITLE, DOWNLOAD_PROMPT, CURRENT, STOP_PRINT, NEW_PROJECT] {
        assert!(fixture.lines().any(|line| line.ends_with(text)), "{text}");
    }
    assert!(public_url("https://github.com/OrcaSlicer/OrcaSlicer/releases/tag/v2.5.6").is_some());
    for url in ["file:///etc/passwd", "https://user:secret@example.org/", "https://example.org/?token=secret"] {
        assert!(public_url(url).is_none());
    }
}

// StatusPanel::on_abort, using SecondaryCheckDialog from ReleaseNote.cpp.
pub fn cancel_print(ctx: &Context, cat: &Language, running: bool, command: &mut Option<orca_device::Command>) -> bool {
    if !running {
        return false;
    }
    let response = Modal::new(Id::new("cancel-print")).show(ctx, |ui| {
        ui.heading(cat.tr("Cancel print"));
        ui.set_width(330.);
        ui.label(cat.tr(STOP_PRINT));
        confirmation_buttons(ui, cat.tr("Yes"), cat.tr("No"))
    });
    if response.inner == Some(true) {
        *command = Some(orca_device::Command::Stop);
    }
    response.inner.is_none() && !response.should_close()
}
