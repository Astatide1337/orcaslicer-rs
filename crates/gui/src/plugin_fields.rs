//! The plugin settings: `PluginField` with `PluginPickerDialog`, and `PluginConfigField` with `PluginsConfigDialog`.
use super::*;
use crate::controls::Modal;
use crate::look::{self, Look};
use crate::release_dialogs::{dialog_buttons, message_dialog, message_text};
use crate::{fields::Change, widgets::Edit};
use orca_config::{ConfigOption, Value};

/// What a button of a plugin setting asks for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ask {
    Add,
    Select(usize),
}

pub enum Open {
    /// No capability of the wanted type is loaded.
    Nothing,
    Pick {
        change: Change,
        ask: Ask,
        entries: Vec<plugins::Capability>,
        chosen: usize,
    },
    /// The overrides of a preset, edited as their JSON text.
    Configure {
        change: Change,
        text: String,
    },
}

/// The list with `name` added, or put in the place of the row that was clicked.
fn picked(option: &ConfigOption, ask: Ask, name: &str) -> ConfigOption {
    let mut next = option.clone();
    if let Value::Strings(values) = &mut next.value {
        values.retain(|v| !v.is_empty());
        match ask {
            Ask::Select(at) if at < values.len() => values[at] = name.to_owned(),
            _ => values.push(name.to_owned()),
        }
    }
    next
}
/// The label of the button, which counts the capabilities that have a configuration of their own.
fn configure_label(cat: &orca_i18n::Language, json: &str) -> String {
    let count = serde_json::from_str::<serde_json::Value>(json).ok().and_then(|v| v.as_array().map(Vec::len));
    match count {
        Some(n) if n > 0 => cat.tr("Configure (%d)").replace("%d", &n.to_string()),
        _ => format!("{}...", cat.tr("Configure")),
    }
}

/// A button as high as the fields above it (`ButtonType::Parameter`).
fn parameter(ui: &mut Ui, rect: Rect, text: &str) -> Response {
    let look = Look::of(ui);
    let enabled = ui.is_enabled();
    let r = ui.interact(rect, ui.id().with(text), if enabled { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    let (fill, ink, edge) = look.choice_button(enabled, false, r.hovered(), r.has_focus());
    ui.painter().rect(rect, 4., fill, Stroke::new(1., edge), StrokeKind::Inside);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(look::TEXT), ink);
    r
}
pub fn configure(ui: &mut Ui, json: &str, cat: &orca_i18n::Language) -> Option<Edit> {
    let (rect, _) = ui.allocate_exact_size(vec2(144., 26.), Sense::hover());
    parameter(ui, rect, &configure_label(cat, json)).clicked().then(|| Edit::Configure(json.to_owned()))
}
/// The button that adds a plugin, above a row for each plugin that the setting names.
pub fn list(ui: &mut Ui, option: &ConfigOption, cat: &orca_i18n::Language) -> Option<Edit> {
    let Value::Strings(values) = &option.value else { return None };
    let look = Look::of(ui);
    let mut commit = None;
    let row = |ui: &mut Ui, height: f32| {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        Rect::from_min_max(rect.min + vec2(11., 0.), rect.max - vec2(11., 0.))
    };
    // The panel of the original leaves room above its button.
    ui.add_space(35.);
    let add = row(ui, 26.);
    if parameter(ui, add, &format!("+ {}", cat.tr("Add plugin"))).clicked() {
        commit = Some(Edit::Plugin(Ask::Add));
    }
    ui.add_space(10.);
    for (at, name) in values.iter().filter(|v| !v.is_empty()).enumerate() {
        let whole = row(ui, 27.);
        let (field, cross) = whole.split_left_right_at_x(whole.right() - 28.);
        let id = ui.id().with(("plugin", at));
        let choose = ui.interact(field, id, Sense::click());
        choose.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
        let line = if choose.hovered() { look::TEAL } else { look.line };
        ui.painter().rect_stroke(field, 0., Stroke::new(1., line), StrokeKind::Inside);
        let font = FontId::proportional(look::TEXT);
        ui.painter().text(field.left_center() + vec2(9., 0.), Align2::LEFT_CENTER, name, font, look.text);
        if choose.clicked() {
            commit = Some(Edit::Plugin(Ask::Select(at)));
        }
        let remove = ui.interact(cross, id.with("remove"), Sense::click());
        remove.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, cat.tr("Remove plugin")));
        let ink = if remove.hovered() { look::TEAL } else { look.soft };
        for x in [-5., 5.] {
            let c = cross.center();
            ui.painter().line_segment([c + vec2(x, -5.), c + vec2(-x, 5.)], Stroke::new(1.2, ink));
        }
        if remove.tip(cat.tr("Remove plugin")).clicked() {
            let mut next = option.clone();
            if let Value::Strings(values) = &mut next.value {
                values.retain(|v| !v.is_empty());
                values.remove(at);
            }
            commit = Some(Edit::Reset(next));
        }
        ui.add_space(4.);
    }
    commit
}

impl App {
    pub(super) fn ask_plugin(&mut self, change: Change, ask: Ask) {
        let entries = self.plugins.pipeline_capabilities();
        self.settings.plugin =
            Some(if entries.is_empty() { Open::Nothing } else { Open::Pick { change, ask, entries, chosen: 0 } });
    }
    pub(super) fn plugin_field_dialog(&mut self, ctx: &Context) {
        let Some(open) = self.settings.plugin.take() else { return };
        match open {
            Open::Nothing => {
                let mut done = false;
                let modal = message_dialog(ctx, "plugin selection", 450.).show(ctx, |ui| {
                    ui.set_width(450.);
                    let logo = self.icon("info");
                    let text =
                        self.tr("No plugins capabilities available for this type.\nEnable or install some to use.");
                    message_text(ui, &self.tr("Plugin Selection"), &text, logo);
                    done = dialog_buttons(ui, &[(&self.tr("OK"), true)], 0).is_some();
                });
                if !done && !modal.should_close() {
                    self.settings.plugin = Some(Open::Nothing);
                }
            }
            Open::Pick { change, ask, entries, mut chosen } => {
                let mut answer = None;
                let modal = Modal::new(Id::new("plugin picker")).margin(10).show(ctx, |ui| {
                    let kind = "slicing-pipeline";
                    crate::controls::title(ui, self.tr("Select %s Plugin").replace("%s", kind));
                    ui.set_width(400.);
                    ui.label(self.tr("Choose a %s plugin from the list below.").replace("%s", kind));
                    ui.add_space(5.);
                    let label = |i: usize| format!("{} — {}", entries[i].name, entries[i].package);
                    ComboBox::from_id_salt("plugin").width(400.).show_index(ui, &mut chosen, entries.len(), label);
                    answer = crate::release_dialogs::confirmation_buttons(ui, &self.tr("OK"), &self.tr("Cancel"));
                });
                match answer.or(modal.should_close().then_some(false)) {
                    Some(true) => self.take_plugin(change, ask, &entries[chosen]),
                    Some(false) => {}
                    None => self.settings.plugin = Some(Open::Pick { change, ask, entries, chosen }),
                }
            }
            Open::Configure { change, mut text } => {
                let title = match change.key {
                    "printer_plugin_config_overrides" => "Printer plugins",
                    "filament_plugin_config_overrides" => "Filament plugins",
                    _ => "Process plugins",
                };
                let used = self.editor.scene.config.strings("slicing_pipeline_plugin").unwrap_or_default();
                let unused = text.trim().is_empty() && used.iter().all(String::is_empty);
                let preset = self.settings.bundle.as_ref().and_then(|b| match change.key {
                    "printer_plugin_config_overrides" => b.printers.edited.as_ref().map(|p| p.name.clone()),
                    "filament_plugin_config_overrides" => b.filament_names.first().cloned(),
                    _ => b.prints.edited.as_ref().map(|p| p.name.clone()),
                });
                let modal = Modal::new(Id::new("plugin configuration")).margin(16).show(ctx, |ui| {
                    crate::controls::title(ui, self.tr(title));
                    let screen = ui.ctx().content_rect().size();
                    let size = vec2((screen.x - 60.).min(780.), (screen.y - 100.).min(590.));
                    ui.set_min_size(size);
                    ui.set_width(size.x);
                    let bold = look::bold(ui, look::TEXT + 2.);
                    ui.label(RichText::new(preset.unwrap_or_default()).font(bold));
                    ui.add_space(20.);
                    if unused {
                        ui.label(self.tr("This preset does not use any plugin capabilities"));
                        ui.separator();
                    } else {
                        ui.label(self.tr("Capabilities"));
                        ui.add(TextEdit::multiline(&mut text).code_editor().desired_width(size.x).desired_rows(20));
                    }
                });
                if modal.should_close() {
                    self.take_overrides(change, text);
                } else {
                    self.settings.plugin = Some(Open::Configure { change, text });
                }
            }
        }
    }
    fn take_plugin(&mut self, change: Change, ask: Ask, entry: &plugins::Capability) {
        let Some(option) = self.editor.scene.config.get(change.key).cloned() else { return };
        self.apply_field(change, Edit::Reset(picked(&option, ask, &entry.name)));
        // The preset names the package of each capability, which the original adds when it saves.
        let mut manifest = self.editor.scene.config.strings("plugins").unwrap_or_default().to_vec();
        let reference = format!("{};;{}", entry.key, entry.name);
        if !manifest.contains(&reference) {
            manifest.push(reference);
            let set =
                |s: &mut scene::Scene| s.config.set("plugins", Value::Strings(manifest)).map_err(|e| e.to_string());
            if let Err(e) = self.editor.configure_fields(set) {
                self.message = e;
            }
        }
    }
    /// The dialog stores its JSON as it is closed. Text that is not JSON is not stored.
    fn take_overrides(&mut self, change: Change, text: String) {
        let Some(option) = self.editor.scene.config.get(change.key) else { return };
        let Value::String(old) = &option.value else { return };
        if *old == text {
            return;
        }
        if !text.trim().is_empty() && serde_json::from_str::<serde_json::Value>(&text).is_err() {
            self.message = self.tr("The configuration is not valid JSON. Your changes were not saved.");
            return;
        }
        let mut next = option.clone();
        next.value = Value::String(text);
        self.apply_field(change, Edit::Reset(next));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picked_plugin_is_added_or_replaces_its_row() {
        let cat = orca_i18n::Language::load(Path::new("."), "en").unwrap();
        let mut option = ConfigOption { value: Value::Strings(vec![String::new()]), nullable: false, enum_map: None };
        option = picked(&option, Ask::Add, "Mark");
        option = picked(&option, Ask::Add, "Trim");
        option = picked(&option, Ask::Select(0), "Sign");
        assert!(matches!(&option.value, Value::Strings(v) if v == &["Sign", "Trim"]));
        assert_eq!(configure_label(&cat, ""), "Configure...");
        assert_eq!(configure_label(&cat, "[{},{}]"), "Configure (2)");
    }
}
