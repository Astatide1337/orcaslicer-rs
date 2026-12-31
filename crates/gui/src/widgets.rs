//! Widgets draw one option at a time. Edits are validated and committed after drawing.
use crate::controls::{Checkbox, Modal, Tip};
use crate::{
    App,
    fields::{self, Change},
    look::{self, Look},
};
use eframe::egui::*;
use orca_config::{
    ConfigOption, Value,
    defs::{GuiType, OptionDef, PRINT_CONFIG},
};
use orca_i18n::Language;

pub enum Edit {
    Text(String),
    Code(String),
    Reset(ConfigOption),
    Bed,
    Ramming(String),
}
pub struct Field<'a> {
    pub labels: crate::mode::Labels,
    pub system: Option<&'a ConfigOption>,
    pub cat: &'a Language,
    pub def: &'static OptionDef,
    pub option: &'a ConfigOption,
    pub base: &'a ConfigOption,
    pub slot: usize,
    /// The element of the saved preset, which has only the values of one filament.
    pub own: usize,
    pub enabled: bool,
    pub single_gantry: bool,
    /// The hint, with the reason why the setting is not available.
    pub hint: String,
    /// The end of the address of its page in the wiki.
    pub wiki: &'static str,
}
impl Field<'_> {
    pub fn draw(&self, ui: &mut Ui, draft: &mut Option<(Id, String)>) -> Option<Edit> {
        self.draw_inherited(ui, draft, None, "")
    }
    pub fn draw_inherited(
        &self,
        ui: &mut Ui,
        draft: &mut Option<(Id, String)>,
        state: Option<&crate::overrides::Override>,
        preset: &str,
    ) -> Option<Edit> {
        let def = self.def;
        let original = fields::text(self.option, self.slot)?;
        let label = self.cat.tr(if !def.label.is_empty() {
            def.label
        } else if !def.full_label.is_empty() {
            def.full_label
        } else {
            def.key
        });
        let mut commit = None;
        let look = Look::of(ui);
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 33.), Sense::hover());
        // `OG_CustomCtrl`: the label from 34, the field from 290 with a width of 144.
        let wide = (row.width() / 470.).min(1.5);
        let mut child = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)));
        child.spacing_mut().item_spacing.x = 4.;
        let ui = &mut child;
        if let Some(state) = state {
            let id = ui.id().with(("last meaningful", preset));
            let mut checked = state.checked;
            let previous = ui.data(|d| d.get_temp::<String>(id));
            let next = state.toggle(self.option, self.slot, previous.as_deref());
            let available = next.is_ok() && self.enabled && !def.readonly;
            let response = ui
                .add_enabled(available, Checkbox::without_text(&mut checked))
                .tip_disabled(self.cat.tr(next.as_ref().err().map_or(def.tooltip, String::as_str)))
                .tip(self.cat.tr(if checked { "Reset" } else { "N/A" }));
            if response.changed() {
                if state.checked {
                    ui.data_mut(|d| d.insert_temp(id, original.clone()));
                }
                commit = next.ok().map(Edit::Reset);
            }
        }
        let changed = fields::text(self.base, self.own).as_ref() != Some(&original);
        let system = self.system.and_then(|v| fields::text(v, self.own)).as_ref() == Some(&original);
        let colour = self.labels.field(system, changed);
        if changed && !def.readonly {
            let place = Rect::from_center_size(pos2(row.left() + 290. * wide - 9., row.center().y), Vec2::splat(16.));
            let reset = look::undo(ui, place, ui.id().with("reset"))
                .tip(self.cat.tr("Click to drop current modifications and reset to saved value."));
            if reset.clicked() {
                let mut reset = self.base.clone();
                if self.option.is_vector()
                    && !matches!(self.option.value, Value::Points(_) | Value::PointsGroups(_) | Value::IntsGroups(_))
                    && self.base.len().is_some_and(|n| n > 0)
                {
                    reset = self.option.clone();
                    if reset.set_at(self.base, self.slot, self.own.min(self.base.len().unwrap() - 1)).is_err() {
                        return None;
                    }
                }
                commit = Some(Edit::Reset(reset));
            }
        }
        ui.advance_cursor_after_rect(Rect::from_min_max(
            row.min,
            pos2((row.left() + 30.).max(ui.cursor().left()), row.max.y),
        ));
        let enabled = state.is_none_or(|v| v.checked && v.reason.is_none());
        let original = if let Some(v) = state.filter(|s| !s.checked) {
            v.inherited.clone().unwrap_or_else(|| self.cat.tr("N/A").to_string())
        } else {
            original
        };
        ui.add_enabled_ui(!def.readonly && self.enabled && enabled, |ui| {
            let start = row.left() + 290. * wide;
            let room = Rect::from_min_max(
                pos2(ui.cursor().left(), row.top()),
                pos2(start - if changed { 19. } else { 6. }, row.bottom()),
            );
            self.label(ui, room, RichText::new(label).color(colour).size(look::TEXT));
            ui.advance_cursor_after_rect(Rect::from_min_max(row.min, pos2(start - 4., row.max.y)));
            let size = vec2(144., 33.);
            let place = Rect::from_min_size(pos2(start, row.top()), size);
            let whole = ui.interact(place, ui.id().with("hint"), Sense::hover());
            whole.tip(&self.hint).tip_disabled(&self.hint);
            if matches!(self.option.value, Value::Bool(_) | Value::Bools(_)) && original != "nil" {
                let mut value = original == "1";
                if look::check(ui, &mut value).changed() {
                    commit = Some(Edit::Text(u8::from(value).to_string()));
                }
            } else if !def.enum_values.is_empty() && matches!(self.option.value, Value::Enum(_) | Value::Enums(_)) {
                let label = |i: usize| {
                    self.cat.tr(if self.single_gantry && i < 2 {
                        ["Left", "Right"][i]
                    } else {
                        def.enum_labels.get(i).copied().unwrap_or(def.enum_values[i])
                    })
                };
                let name = def.enum_values.iter().position(|v| *v == original).map_or(original.as_str(), label);
                let box_ = look::choice(ui, size, 0, name, None);
                crate::controls::list(&box_, |ui| {
                    for (i, &v) in def.enum_values.iter().enumerate() {
                        if self.single_gantry && i >= 2 {
                            break;
                        }
                        if crate::controls::row(ui, v == original, label(i)).clicked() {
                            commit = Some(Edit::Text(v.into()));
                        }
                    }
                });
            } else if def.key == "printable_area" {
                if ui.button(format!("{} …", self.cat.tr("Set"))).tip(&original).clicked() {
                    commit = Some(Edit::Bed);
                }
            } else if def.key == "filament_ramming_parameters" {
                if ui.button(format!("{} …", self.cat.tr("Set"))).tip(&original).clicked() {
                    commit = Some(Edit::Ramming(original));
                }
            } else if def.is_code || def.multiline {
                if ui.button(self.cat.tr("Edit")).tip(&original).clicked() {
                    commit = Some(Edit::Code(original));
                }
            } else if def.gui_type == GuiType::Color || def.key.ends_with("_colour") {
                let mut rgb =
                    Color32::from_hex(&original).map(|c| c.to_array()[..3].try_into().unwrap()).unwrap_or([255; 3]);
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    commit = Some(Edit::Text(format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])));
                }
            } else {
                let id = ui.id().with("value");
                let percents = matches!(self.option.value, Value::Percent(_) | Value::Percents(_));
                let shown = if percents { original.trim_end_matches('%') } else { &original };
                let mut text = draft.as_ref().filter(|d| d.0 == id).map_or_else(|| shown.to_owned(), |d| d.1.clone());
                let percent = original.ends_with('%');
                let either = matches!(self.option.value, Value::FloatOrPercent(_) | Value::FloatsOrPercents(_));
                let unit = match either {
                    true if percent => "%",
                    true => def.sidetext.split_whitespace().next().unwrap_or("mm"),
                    false => self.cat.tr(def.sidetext),
                };
                let (field, _) = ui.allocate_exact_size(size, Sense::hover());
                let focus = ui.memory(|m| m.has_focus(id));
                let line = if focus || ui.rect_contains_pointer(field) { look::TEAL } else { look.line };
                let fill = if ui.is_enabled() { look.panel } else { look.header };
                ui.painter().rect(field, 0., fill, Stroke::new(1., line), StrokeKind::Inside);
                let unit = ui.painter().layout_no_wrap(unit.into(), FontId::proportional(12.), look.soft);
                let at = field.right_bottom() - unit.size() - vec2(9., 5.);
                let place = Rect::from_min_size(at, unit.size());
                ui.painter().galley(at, unit, look.soft);
                if either && ui.interact(place.expand(3.), id.with("unit"), Sense::click()).clicked() {
                    commit = Some(Edit::Text(if percent {
                        original.trim_end_matches('%').into()
                    } else {
                        format!("{original}%")
                    }));
                }
                let mut left = 4.;
                if let (Value::Int(_) | Value::Ints(_), Ok(number)) = (&self.option.value, original.parse::<i32>()) {
                    left = 25.;
                    let next = number.saturating_add(look::arrows(ui, field, id));
                    if next != number && (def.min..=def.max).contains(&(next as f32)) {
                        commit = Some(Edit::Text(next.to_string()));
                    }
                }
                let entry = Rect::from_min_max(field.min + vec2(left, 0.), pos2(place.left() - 2., field.max.y));
                let input = TextEdit::singleline(&mut text).id(id).frame(false).font(FontId::proportional(look::TEXT));
                let response = ui.put(entry, input.vertical_align(Align::Center).margin(Margin::ZERO));
                if response.changed() {
                    *draft = Some((id, text.clone()));
                }
                if response.lost_focus() && draft.as_ref().is_some_and(|d| d.0 == id) {
                    *draft = None;
                    if !ui.input(|i| i.key_pressed(Key::Escape)) {
                        commit = Some(Edit::Text(text));
                    }
                }
            }
        });
        commit
    }
    /// The name of a setting, which opens its page in the wiki.
    fn label(&self, ui: &mut Ui, room: Rect, text: RichText) {
        let id = ui.id().with("label");
        let over = !self.wiki.is_empty() && ui.rect_contains_pointer(room);
        let text = Label::new(if over { text.underline() } else { text }).truncate();
        let layout = Layout::left_to_right(Align::Center);
        let place = ui.scope_builder(UiBuilder::new().max_rect(room).layout(layout), |ui| ui.add(text).rect);
        if self.wiki.is_empty() {
            ui.interact(place.inner, id, Sense::hover()).tip(&self.hint).tip_disabled(&self.hint);
            return;
        }
        let url = crate::hints::wiki(self.wiki);
        let hint = format!("{url}\n\n{}", self.hint);
        let label = ui.interact(place.inner, id, Sense::click()).tip(&hint).tip_disabled(&hint);
        if label.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            ui.ctx().open_url(OpenUrl::new_tab(url));
        }
    }
}
impl App {
    pub fn apply_field(&mut self, mut change: Change, edit: Edit) {
        match edit {
            Edit::Code(text) => {
                let editor = crate::gcode_dialog::CodeEditor::new(text, change.key, &self.editor.scene.config);
                self.settings.code = Some((change, editor));
                return;
            }
            Edit::Bed => {
                self.settings.bed = Some(crate::bed_shape::Dialog::new(&self.editor.scene.config));
                return;
            }
            Edit::Ramming(text) => {
                self.settings.ramming = Some(crate::ramming::Editor::new(change, &text));
                return;
            }
            Edit::Reset(opt) => change.value = opt,
            Edit::Text(text) if change.key == "imex_mode_gcodes" => {
                if change.revision != self.editor.revision {
                    self.message = "Project changed while editing settings".into();
                } else {
                    self.change_modes(crate::modes_editor::Action::Template(change.index, text));
                }
                return;
            }
            Edit::Text(text) => match fields::parse(&change.value, change.index, &text) {
                Ok(v) => change.value = v,
                Err(e) => {
                    self.message = e;
                    return;
                }
            },
        }
        self.finish_field(change);
    }
    fn finish_field(&mut self, mut change: Change) {
        let before = self.editor.scene.config.clone();
        match change.commit(&mut self.editor) {
            Ok(Some(prompt)) => self.settings.pending = Some((change, prompt)),
            Ok(None) => {
                self.message.clear();
                if change.scope == fields::Scope::Global
                    && let Err(e) = self.sync_edits(&before, change.kind)
                {
                    self.message = e.to_string();
                }
                if matches!(change.key, "long_retractions_when_cut" | "filament_long_retractions_when_cut")
                    && let Err(e) = self.auto_flush(&["all"], None, None)
                {
                    self.message = e.to_string();
                }
            }
            Err(e) => self.message = e,
        }
    }
    pub fn settings_dialogs(&mut self, ctx: &Context) {
        if let Some((change, mut editor)) = self.settings.code.take() {
            let mut result = None;
            for name in crate::gcode_dialog::icon_names() {
                self.icon(name);
            }
            let modal = Modal::new(Id::new("gcode editor")).show(ctx, |ui| {
                if let Some(key) = editor.placeholder_key {
                    crate::controls::title(ui, self.tr("Edit Custom G-code (%1%)").replace("%1%", key));
                    editor.show(ui, &self.cat, &self.icons);
                } else {
                    crate::controls::title(ui, self.tr(PRINT_CONFIG.get(change.key).unwrap().label));
                    ScrollArea::vertical().max_height(400.).show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut editor.text).code_editor().desired_width(560.).desired_rows(16),
                        );
                    });
                }
                crate::controls::answers(ui, |ui| {
                    if crate::controls::main(ui, true, self.tr("OK")).clicked() {
                        result = Some(true);
                    }
                    if crate::controls::other(ui, true, self.tr("Cancel")).clicked() {
                        result = Some(false);
                    }
                });
            });
            match result.or(modal.should_close().then_some(false)) {
                Some(true) => self.apply_field(change, Edit::Text(editor.text)),
                Some(false) => {}
                None => self.settings.code = Some((change, editor)),
            }
        }
        if let Some((mut change, prompt)) = self.settings.pending.take() {
            if let Some(yes) = self.correction_dialog(ctx, &prompt) {
                change.answers.history.push(yes);
                self.finish_field(change);
            } else {
                self.settings.pending = Some((change, prompt));
            }
        }
    }
    pub(super) fn preset_load_dialog(&mut self, ctx: &Context) {
        if let Some((mut load, prompt)) = self.settings.preset_load.take() {
            if let Some(yes) = self.correction_dialog(ctx, &prompt) {
                load.history.push(yes);
                self.finish_preset_load(load);
            } else {
                self.settings.preset_load = Some((load, prompt));
            }
        }
    }
    fn correction_dialog(&mut self, ctx: &Context, prompt: &crate::update::Prompt) -> Option<bool> {
        use crate::release_dialogs::{dialog_buttons, message_dialog, message_text};
        let mut message = self.tr(prompt.text);
        if !prompt.note.is_empty() {
            if prompt.limit.is_some() || matches!(prompt.choice, "Yes" | "Enable") {
                message.push_str("\n\n");
            }
            message.push_str(&self.tr(prompt.note));
        }
        if let Some(limit) = prompt.limit {
            message = message.replace("%g", &limit.to_string());
        }
        let (yes, no) = match prompt.choice {
            "" => ("OK", None),
            "Adjust" => ("Adjust", Some("Ignore")),
            "Enable" => ("Enable", Some("Cancel")),
            "Yes" => ("Yes", Some("No")),
            choice => {
                message.push_str("\n\n");
                message.push_str(&self.tr(choice));
                ("Yes", Some("No"))
            }
        };
        let yes = self.tr(yes);
        let no = no.map(|no| self.tr(no));
        let mut buttons = vec![(yes.as_str(), true)];
        buttons.extend(no.as_deref().map(|no| (no, true)));
        let logo = self.icon("exclamation");
        let width = 460_f32.min(ctx.content_rect().width() - 24.);
        let response = message_dialog(ctx, "configuration warning", width).show(ctx, |ui| {
            ui.set_width(width);
            message_text(ui, &self.tr("Warning"), &message, logo);
            dialog_buttons(ui, &buttons, 0)
                .map(|answer| answer == 0)
                .or_else(|| ui.input(|i| i.key_pressed(Key::Enter)).then_some(true))
        });
        response.inner.or_else(|| response.should_close().then_some(no.is_none()))
    }
}
