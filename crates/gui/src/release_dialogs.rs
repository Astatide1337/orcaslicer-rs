//! ReleaseNote.cpp and GUI_App.cpp application update dialogs.
use super::*;

use crate::look::Look;

pub(super) fn message_dialog(ctx: &Context, id: &str, width: f32) -> Modal {
    let look = Look::new(ctx.style().visuals.dark_mode);
    let frame = Frame::new().inner_margin(10).stroke(Stroke::new(1., look.line)).fill(look.panel);
    let area = Modal::default_area(Id::new(id)).default_size(vec2(width, 0.));
    Modal::new(Id::new(id)).area(area).frame(frame).backdrop_color(Color32::TRANSPARENT)
}

pub(super) const MESSAGE_TEXT_INSET: f32 = 25. + 64. + 20. - 10.;

pub(super) fn message_text(ui: &mut Ui, title: &str, text: &str, logo: Option<Image<'_>>) {
    ui.response().widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, title));
    ui.add_space(10.);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        ui.add_space(15.);
        if let Some(logo) = logo {
            ui.add(logo.fit_to_exact_size(Vec2::splat(64.)));
        } else {
            ui.add_space(64.);
        }
        ui.add_space(20.);
        ui.add(Label::new(RichText::new(text).size(look::TEXT)).wrap());
    });
}

pub(super) fn dialog_buttons(ui: &mut Ui, buttons: &[(&str, bool)], primary: usize) -> Option<usize> {
    dialog_footer(ui, buttons, primary, |_| {})
}

/// Right-aligned Choice buttons in source order, with an optional control at the left.
pub(super) fn dialog_footer(
    ui: &mut Ui,
    buttons: &[(&str, bool)],
    primary: usize,
    left: impl FnOnce(&mut Ui),
) -> Option<usize> {
    const GAP: f32 = 10.;
    let look = Look::of(ui);
    let labels = buttons
        .iter()
        .map(|(text, _)| ui.painter().layout_no_wrap((*text).into(), FontId::proportional(look::TEXT), look.text))
        .collect::<Vec<_>>();
    let width = |text: &std::sync::Arc<Galley>| (text.size().x + 24.).max(100.);
    let total: f32 = labels.iter().map(width).sum::<f32>() + GAP * (buttons.len().saturating_sub(1)) as f32;
    ui.add_space(GAP);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.), Layout::left_to_right(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        left(ui);
        let inset = (ui.available_width() - total).max(0.);
        ui.add_space(inset);
        ui.spacing_mut().item_spacing.x = GAP;
        let mut answer = None;
        for (i, ((name, enabled), text)) in buttons.iter().copied().zip(labels).enumerate() {
            let (rect, r) =
                ui.allocate_exact_size(vec2(width(&text), 32.), if enabled { Sense::click() } else { Sense::hover() });
            let selected = i == primary;
            if selected && enabled && ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
            let (fill, foreground, border) = look.choice_button(enabled, selected, r.hovered(), r.has_focus());
            ui.painter().rect(rect, 4., fill, Stroke::new(1., border), StrokeKind::Inside);
            ui.painter().galley_with_override_text_color(rect.center() - text.size() / 2., text, foreground);
            if r.clicked() {
                answer = Some(i);
            }
        }
        answer
    })
    .inner
}

pub fn confirmation_buttons(ui: &mut Ui, confirm: &str, cancel: &str) -> Option<bool> {
    dialog_buttons(ui, &[(confirm, true), (cancel, true)], 0).map(|i| i == 0)
}

/// For what cannot be undone (`wxNO_DEFAULT`): Enter declines.
pub fn caution_buttons(ui: &mut Ui, confirm: &str, cancel: &str) -> Option<bool> {
    dialog_buttons(ui, &[(confirm, true), (cancel, true)], 1).map(|i| i == 0)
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
        let logo = self.icon("exclamation");
        let title = self.tr("Warning");
        let message = self.tr(NEW_PROJECT).replace("%s", &filename);
        let response = message_dialog(ctx, "close-gcode-preview", 440.).show(ctx, |ui| {
            ui.set_width(420.);
            message_text(ui, &title, &message, logo);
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
                let response = message_dialog(ctx, "application-release", 640.).show(ctx, |ui| {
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
                    let buttons = [(&*self.tr("Download"), url.is_some()), (&*self.tr("Cancel"), true)];
                    if let Some(choice) = dialog_footer(ui, &buttons, 0, |ui| {
                        ui.checkbox(&mut stable, self.tr("Check for stable updates only"));
                    }) {
                        if choice == 0
                            && let Some(url) = &url
                        {
                            ctx.open_url(OpenUrl::new_tab(url.as_str()));
                        }
                        dismiss = true;
                    }
                });
                dismiss |= response.should_close();
                if stable != self.desktop.flag("check_stable_update_only") {
                    self.desktop.config.settings["app"]["check_stable_update_only"] = stable.into();
                    self.desktop.dirty = true;
                }
            }
            other => {
                let text = if other.is_ok() { CURRENT } else { "Application version check failed" };
                let logo = self.icon("info");
                let response = message_dialog(ctx, "release-status", 360.).show(ctx, |ui| {
                    ui.set_width(340.);
                    message_text(ui, &self.tr("Info"), &self.tr(text), logo);
                    dismiss = dialog_buttons(ui, &[(&self.tr("OK"), true)], 0).is_some();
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
    let response = message_dialog(ctx, "cancel-print", 350.).show(ctx, |ui| {
        ui.heading(cat.tr("Cancel print"));
        ui.set_width(330.);
        ui.label(cat.tr(STOP_PRINT));
        caution_buttons(ui, cat.tr("Yes"), cat.tr("No"))
    });
    if response.inner == Some(true) {
        *command = Some(orca_device::Command::Stop);
    }
    response.inner.is_none() && !response.should_close()
}

/// Enter answers a question whose answer cannot be taken back with "No".
#[test]
fn enter_does_not_stop_a_print() {
    let (ctx, mut command) = (Context::default(), None);
    let cat = Language::load(std::path::Path::new("/"), "en").unwrap();
    let mut open = true;
    for frame in 0..4 {
        let press = egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let events = if frame == 2 { vec![press] } else { vec![] };
        let input = RawInput { events, focused: true, ..Default::default() };
        let _ = ctx.run(input, |ctx| open = open && cancel_print(ctx, &cat, true, &mut command));
        assert_eq!(open, frame < 2);
    }
    assert!(command.is_none());
}
