//! ReleaseNote.cpp and GUI_App.cpp application update dialogs.
use super::*;

pub(super) fn message_dialog(ctx: &Context, id: &str, width: f32) -> Modal {
    let _ = (ctx, width);
    Modal::new(Id::new(id)).margin(10)
}

pub(super) const MESSAGE_TEXT_INSET: f32 = 25. + 64. + 20. - 10.;

pub(super) fn message_text(ui: &mut Ui, title: &str, text: &str, logo: Option<Image<'_>>) {
    crate::controls::title(ui, title);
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
        ui.add(Label::new(message_words(ui, text)).wrap());
    });
}
/// The original shows messages as a web page, whose letters are a little wider apart.
fn message_words(ui: &Ui, text: &str) -> egui::text::LayoutJob {
    let format = egui::TextFormat {
        font_id: FontId::proportional(look::TEXT),
        color: ui.visuals().text_color(),
        extra_letter_spacing: 0.41,
        line_height: Some(19.),
        ..Default::default()
    };
    egui::text::LayoutJob::single_section(text.into(), format)
}

/// `MsgDialog`: a message with its picture at the left, as wide as its longest line up to 68 em. A closed box answers
/// with the last button.
pub(super) fn message_box(
    ctx: &Context,
    id: &str,
    (title, text): (&str, &str),
    logo: Option<Image<'_>>,
    buttons: &[&str],
) -> Option<usize> {
    message_box_with(ctx, id, (title, text), logo, buttons, None)
}

/// `RichMessageDialog`: a message with a box to tick below its text.
pub(super) fn message_box_with(
    ctx: &Context,
    id: &str,
    (title, text): (&str, &str),
    logo: Option<Image<'_>>,
    buttons: &[&str],
    tick: Option<(&mut bool, String)>,
) -> Option<usize> {
    let labels: Vec<_> = buttons.iter().map(|b| (*b, true)).collect();
    let room = ctx.content_rect().width() - 24. - MESSAGE_TEXT_INSET;
    // The key press that opened the message doesn't answer it.
    let (seen, frame) = (egui::Id::new((id, title, text)), ctx.cumulative_frame_nr());
    let open = ctx.data_mut(|d| {
        let last = d.get_temp::<u64>(seen);
        d.insert_temp(seen, frame);
        last.is_some_and(|last| last + 1 >= frame)
    });
    let response = message_dialog(ctx, id, 0.).show(ctx, |ui| {
        // The buttons stay to the right of the logo.
        let mut answers: f32 = buttons.iter().map(|b| button_width(ui, b) + 10.).sum();
        if let Some((_, name)) = &tick {
            answers += button_width(ui, name);
        }
        let words = message_words(ui, text);
        let line = ui.fonts_mut(|f| f.layout_job(words)).size().x;
        ui.set_width(MESSAGE_TEXT_INSET + (18. + line).min(824.).min(room + 8.).max(answers + 10.));
        message_text(ui, title, text, logo);
        let left = |ui: &mut Ui| {
            if let Some((on, name)) = tick {
                ui.add_space(MESSAGE_TEXT_INSET);
                ui.spacing_mut().icon_spacing = 5.;
                crate::controls::tick(ui, on, RichText::new(name).size(look::TEXT * 13. / 14.));
            }
        };
        dialog_footer(ui, &labels, 0, left)
            .or_else(|| (open && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter))).then_some(0))
    });
    response.inner.or_else(|| response.should_close().then_some(buttons.len() - 1))
}

pub(super) fn dialog_buttons(ui: &mut Ui, buttons: &[(&str, bool)], primary: usize) -> Option<usize> {
    dialog_footer(ui, buttons, primary, |_| {})
}

fn button_width(ui: &Ui, text: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(text.into(), FontId::proportional(look::TEXT), Color32::PLACEHOLDER);
    (galley.size().x + 24.).max(100.)
}

/// Right-aligned Choice buttons in source order, with an optional control at the left.
pub(super) fn dialog_footer(
    ui: &mut Ui,
    buttons: &[(&str, bool)],
    primary: usize,
    left: impl FnOnce(&mut Ui),
) -> Option<usize> {
    const GAP: f32 = 10.;
    let total =
        buttons.iter().map(|(text, _)| button_width(ui, text)).sum::<f32>() + GAP * (buttons.len().max(1) - 1) as f32;
    controls::footer(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.;
        left(ui);
        ui.add_space((ui.available_width() - total).max(0.));
        ui.spacing_mut().item_spacing.x = GAP;
        let mut answer = None;
        for (i, (name, enabled)) in buttons.iter().copied().enumerate() {
            let r = controls::answer(ui, enabled, i == primary, name);
            if i == primary && enabled && ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            if r.clicked() {
                answer = Some(i);
            }
        }
        answer
    })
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
        let (yes, no) = (self.tr("Yes"), self.tr("No"));
        match message_box(ctx, "close-gcode-preview", (&title, &message), logo, &[&yes, &no]) {
            Some(0) => self.request(files::Next::New, ctx),
            None => self.help.close_preview = Some(filename),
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
                    crate::controls::title(ui, self.tr(UPDATE_TITLE));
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
                        crate::controls::tick(ui, &mut stable, self.tr("Check for stable updates only"));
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
                let texts = (&*self.tr("Info"), &*self.tr(text));
                dismiss = message_box(ctx, "release-status", texts, logo, &[&self.tr("OK")]).is_some();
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
        crate::controls::title(ui, cat.tr("Cancel print"));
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

/// The Enter that ends an edit opens a message without answering it; the next one answers.
#[test]
fn enter_answers_an_open_message_once() {
    let ctx = Context::default();
    let mut answers = Vec::new();
    for pressed in [true, false, true] {
        let events = [pressed, false].map(|pressed| egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        });
        let input = RawInput { events: events.to_vec(), ..Default::default() };
        let _ = ctx.run(input, |ctx| answers.push(message_box(ctx, "test", ("Title", "Text"), None, &["Yes", "No"])));
    }
    answers.dedup();
    assert_eq!(answers, [None, Some(0)]);
}
