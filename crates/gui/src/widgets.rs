//! Widgets draw one option at a time. Edits are validated and committed after drawing.
use crate::controls::{Checkbox, Modal, Tip};
use crate::{
    App,
    fields::{self, Change},
    lines,
    look::{self, Look},
};
use eframe::egui::*;
use orca_config::{
    ConfigOption, DynamicConfig, Value,
    defs::{GuiType, OptionDef, PRINT_CONFIG},
};
use orca_i18n::Language;
use std::{collections::HashMap, rc::Rc};

pub enum Edit {
    Text(String),
    Code(String),
    /// A button of a plugin list.
    Plugin(crate::plugin_fields::Ask),
    /// The JSON of the plugin configuration of a preset.
    Configure(String),
    Reset(ConfigOption),
    /// A value with a message about what was typed.
    Corrected(ConfigOption, &'static str),
    Bed,
    Ramming(String),
    Colour(String),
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
    pub extra: &'a Extra,
}
/// What a `Field` shows besides the value itself.
#[derive(Default)]
pub struct Extra {
    /// The pictures of values, by value.
    pub icons: Rc<HashMap<&'static str, Image<'static>>>,
    /// The type of each filament and whether it is mixed.
    pub filaments: Vec<(String, bool)>,
    pub colours: DynamicConfig,
    /// `resolve_printer_agent_id`: the agent of a printer that names none.
    pub agent: &'static str,
}
/// A setting whose value is a filament, and whether mixed ones can be chosen (`DynamicFilamentList`).
fn filament(key: &str) -> Option<bool> {
    match key {
        "support_filament" | "support_interface_filament" | "wipe_tower_filament" => Some(false),
        "outer_wall_filament_id"
        | "inner_wall_filament_id"
        | "sparse_infill_filament_id"
        | "internal_solid_filament_id"
        | "top_surface_filament_id"
        | "bottom_surface_filament_id" => Some(true),
        _ => None,
    }
}
/// `NetworkAgentFactory::register_all_agents`
const AGENTS: [(&str, &str); 6] = [
    ("bbl", "Bambu Lab"),
    ("crealityprint", "CrealityPrint"),
    ("moonraker", "Moonraker"),
    ("orca", "Orca"),
    ("qidi", "Qidi"),
    ("snapmaker", "Snapmaker"),
];
impl Field<'_> {
    pub fn name(&self) -> &str {
        let def = self.def;
        self.cat.tr(match () {
            _ if def.key.starts_with("machine_max_") && !def.full_label.is_empty() => def.full_label,
            _ if !def.label.is_empty() => def.label,
            _ if !def.full_label.is_empty() => def.full_label,
            _ => def.key,
        })
    }
    fn changed(&self) -> bool {
        if self.def.gui_flags == "serialized" {
            return !matches!(self.base.equals(self.option), Ok(true));
        }
        fields::text(self.base, self.own) != fields::text(self.option, self.slot)
    }
    /// The colour of the name.
    pub fn colour(&self) -> Color32 {
        let now = fields::text(self.option, self.slot);
        let system = now.is_some() && self.system.and_then(|v| fields::text(v, self.own)) == now;
        self.labels.field(system, self.changed())
    }
    pub fn draw(&self, ui: &mut Ui, draft: &mut Option<(Id, String)>) -> Option<Edit> {
        self.draw_inherited(ui, draft, None, ("", true, 240.))
    }
    /// A row with the name and the value.
    pub fn draw_inherited(
        &self,
        ui: &mut Ui,
        draft: &mut Option<(Id, String)>,
        state: Option<&crate::overrides::Override>,
        (preset, sidebar, width): (&str, bool, f32),
    ) -> Option<Edit> {
        fields::text(self.option, self.slot)?;
        if self.def.gui_type == GuiType::PluginPicker {
            return crate::plugin_fields::list(ui, self.option, self.cat);
        }
        if let Some((height, named)) = lines::text_box(self.def) {
            return self.text_box(ui, draft, (height, named, sidebar, width));
        }
        let check = matches!(self.option.value, Value::Bool(_) | Value::Bools(_));
        let extra = if state.is_some() { 20. } else { 0. };
        let (row, mut room, place) = lines::single(ui, sidebar, (width, extra), check, self.name());
        let place = lines::widen(self.def.key, row, place);
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(row));
        room.min.x += extra;
        name(ui, room, self.name(), self.colour(), self.wiki, &self.hint);
        self.draw_at(ui, draft, state, preset, place)
    }
    /// The checkbox which takes a value from the printer or the process.
    fn overrides(&self, ui: &mut Ui, state: &crate::overrides::Override, preset: &str, row: Rect) -> Option<Edit> {
        let id = ui.id().with(("last meaningful", preset));
        let mut checked = state.checked;
        let previous = ui.data(|d| d.get_temp::<String>(id));
        let next = state.toggle(self.option, self.slot, previous.as_deref());
        let available = next.is_ok() && self.enabled && !self.def.readonly;
        let place =
            Rect::from_center_size(pos2(ui.max_rect().left() + lines::LEFT + 7., row.center().y), Vec2::splat(18.));
        let mut child = ui.new_child(UiBuilder::new().max_rect(place));
        let response = child
            .add_enabled(available, Checkbox::without_text(&mut checked))
            .tip_disabled(self.cat.tr(next.as_ref().err().map_or(self.def.tooltip, String::as_str)))
            .tip(self.cat.tr(if checked { "Reset" } else { "N/A" }));
        if !response.changed() {
            return None;
        }
        if state.checked {
            ui.data_mut(|d| d.insert_temp(id, fields::text(self.option, self.slot).unwrap_or_default()));
        }
        next.ok().map(Edit::Reset)
    }
    /// The arrow and the value.
    pub fn draw_at(
        &self,
        ui: &mut Ui,
        draft: &mut Option<(Id, String)>,
        state: Option<&crate::overrides::Override>,
        preset: &str,
        place: lines::Place,
    ) -> Option<Edit> {
        let def = self.def;
        let original = fields::text(self.option, self.slot)?;
        let mut commit = state.and_then(|state| self.overrides(ui, state, preset, place.field));
        match self.reset(ui, place.undo) {
            Some(None) => return None,
            Some(reset) => commit = reset,
            None => {}
        }
        let enabled = state.is_none_or(|v| v.checked && v.reason.is_none());
        let original = match state.filter(|s| !s.checked) {
            Some(v) => v.inherited.clone().unwrap_or_else(|| self.cat.tr("N/A").to_string()),
            None => original,
        };
        ui.interact(place.field, ui.id().with("hint"), Sense::hover()).tip(&self.hint).tip_disabled(&self.hint);
        let layout = Layout::left_to_right(Align::Center);
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(place.field).layout(layout));
        // A setting that is not available has its own colours.
        ui.visuals_mut().disabled_alpha = 1.;
        if def.readonly || !self.enabled || !enabled {
            ui.disable();
        }
        let size = place.field.size();
        if matches!(self.option.value, Value::Bool(_) | Value::Bools(_)) && original != "nil" {
            let mut value = original == "1";
            // The square of the original begins where the other fields do.
            ui.add_space(-1.5);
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
            let now = def.enum_values.iter().position(|v| *v == original);
            let icon = |i: usize| self.extra.icons.get(def.enum_values[i]).cloned();
            let box_ = look::choice(ui, size, 0, "", None);
            let picture = now.and_then(icon);
            let at = look::choice_text(ui, &box_, now.map_or(original.as_str(), label), picture.is_some());
            if let Some(picture) = picture {
                picture.paint_at(ui, at);
            }
            crate::controls::list(&box_, |ui| {
                for (i, &v) in def.enum_values.iter().enumerate() {
                    if self.single_gantry && i >= 2 {
                        break;
                    }
                    if crate::controls::picture_row(ui, v == original, label(i), icon(i)).clicked() {
                        commit = Some(Edit::Text(v.into()));
                    }
                }
            });
        } else if let Some(mixed) = filament(def.key) {
            let now = original.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            let slots = || self.extra.filaments.iter().enumerate().filter(|(_, f)| mixed || !f.1);
            let box_ = look::choice(ui, size, 0, "", None);
            let chosen = slots().find(|(i, _)| Some(*i) == now);
            let text = chosen.map_or(self.cat.tr("Default"), |(_, f)| &f.0);
            let at = look::choice_text(ui, &box_, text, chosen.is_some());
            if let Some((i, _)) = chosen {
                crate::colour::paint_numbered(ui, at, &self.extra.colours, i);
            }
            crate::controls::list(&box_, |ui| {
                if crate::controls::picture_row(ui, chosen.is_none(), self.cat.tr("Default"), None).clicked() {
                    commit = Some(Edit::Text("0".into()));
                }
                for (i, (name, _)) in slots() {
                    let on = chosen.is_some_and(|c| c.0 == i);
                    let row = crate::controls::wide_row(ui, on, name, 29.);
                    let at = pos2(row.rect.left() + crate::controls::TICK + 12., row.rect.center().y);
                    crate::colour::paint_numbered(
                        ui,
                        Rect::from_center_size(at, Vec2::splat(24.)),
                        &self.extra.colours,
                        i,
                    );
                    if row.clicked() {
                        commit = Some(Edit::Text((i + 1).to_string()));
                    }
                }
            });
        } else if lines::point(def.key) {
            commit = self.point(ui, draft).or(commit);
        } else if def.key == "printer_agent" {
            let (known, usual) = (AGENTS.iter().find(|a| a.0 == original), self.extra.agent);
            let now = if original.is_empty() { AGENTS.iter().find(|a| a.0 == usual) } else { known };
            let missing = self.cat.tr("%1% (missing)").replacen("%1%", &original, 1);
            let box_ = look::choice(ui, size, 0, now.map_or(missing.as_str(), |a| a.1), None);
            crate::controls::list(&box_, |ui| {
                crate::controls::split(ui, self.cat.tr("System agents"));
                for (id, name) in AGENTS {
                    if crate::controls::row(ui, now.is_some_and(|a| a.0 == id), self.cat.tr(name)).clicked() {
                        commit = Some(Edit::Text(if id == usual { String::new() } else { id.into() }));
                    }
                }
            });
        } else if def.key == "printable_area" {
            if crate::controls::set(ui, ui.is_enabled(), self.cat).clicked() {
                commit = Some(Edit::Bed);
            }
        } else if def.key == "filament_ramming_parameters" {
            if crate::controls::set(ui, ui.is_enabled(), self.cat).clicked() {
                commit = Some(Edit::Ramming(original));
            }
        } else if def.gui_type == GuiType::PluginConfig {
            commit = crate::plugin_fields::configure(ui, &original, self.cat).or(commit);
        } else if def.gui_type == GuiType::Color || def.key.ends_with("_colour") {
            commit = colour_button(ui, &original, self.cat).or(commit);
        } else {
            commit = self.text(ui, draft, original).or(commit);
        }
        commit
    }
    /// `PointCtrl`
    fn point(&self, ui: &mut Ui, draft: &mut Option<(Id, String)>) -> Option<Edit> {
        let look = Look::of(ui);
        let now = match &self.option.value {
            Value::Point(v) => *v,
            Value::Points(v) => *v.get(self.slot).or(v.first())?,
            _ => return None,
        };
        let mut next = now;
        let mut wrong = None;
        let (fill, ink) = if ui.is_enabled() { (look.panel, look.text) } else { (look.disabled(), look.soft) };
        let whole = ui.max_rect();
        for (axis, icon) in ["inputbox_x", "inputbox_y"].into_iter().enumerate() {
            let field = Rect::from_min_size(whole.min + vec2(147. * axis as f32, 0.), vec2(144., whole.height()));
            let id = ui.id().with(("value", axis));
            let active = ui.is_enabled() && (ui.memory(|m| m.has_focus(id)) || ui.rect_contains_pointer(field));
            let line = if active { look::TEAL } else { look.line };
            ui.painter().rect(field, 0., fill, Stroke::new(1., line), StrokeKind::Inside);
            if let Some(icon) = self.extra.icons.get(icon) {
                icon.clone()
                    .paint_at(ui, Rect::from_center_size(field.left_center() + vec2(13., 0.), Vec2::splat(16.)));
            }
            let unit = ui.painter().layout_no_wrap(
                self.cat.tr(self.def.sidetext).into(),
                FontId::proportional(12.),
                look.soft,
            );
            let at = (field.right_bottom() - unit.size() - vec2(9., 5.)).round();
            let entry = Rect::from_min_max(field.min + vec2(21., 0.), pos2(at.x - 2., field.max.y));
            ui.painter().galley(at, unit, look.soft);
            let shown = if now[axis].fract() == 0. { format!("{}", now[axis]) } else { format!("{:.2}", now[axis]) };
            let mut text = draft.as_ref().filter(|d| d.0 == id).map_or(shown, |d| d.1.clone());
            let input = TextEdit::singleline(&mut text).id(id).frame(false).text_color(ink);
            let input = input.font(FontId::proportional(look::TEXT)).vertical_align(Align::Center);
            let response = ui.put(entry, input.margin(Margin::ZERO));
            if response.changed() {
                *draft = Some((id, text.clone()));
            }
            if response.lost_focus() && draft.as_ref().is_some_and(|d| d.0 == id) {
                *draft = None;
                if !ui.input(|i| i.key_pressed(Key::Escape)) {
                    match text.trim().replace(',', ".").parse::<f64>() {
                        Ok(value) => {
                            if !self.def.is_value_valid(value) {
                                wrong = Some("Value is out of range.");
                            }
                            next[axis] = value.clamp(self.def.min.into(), self.def.max.into());
                        }
                        Err(_) => wrong = Some("Invalid numeric."),
                    }
                }
            }
        }
        if next == now && wrong.is_none() {
            return None;
        }
        let mut option = self.option.clone();
        match &mut option.value {
            Value::Point(v) => *v = next,
            Value::Points(v) => *v.get_mut(self.slot)? = next,
            _ => return None,
        }
        Some(match wrong {
            Some(text) => Edit::Corrected(option, text),
            None => Edit::Reset(option),
        })
    }
    /// The arrow of a changed value. A click takes the value back, which fails for an unknown element.
    fn reset(&self, ui: &mut Ui, place: Rect) -> Option<Option<Edit>> {
        if !self.changed() || self.def.readonly {
            return None;
        }
        let arrow = look::undo(ui, place, ui.id().with("reset"))
            .tip(self.cat.tr("Click to drop current modifications and reset to saved value."));
        if !arrow.clicked() {
            return None;
        }
        let whole = matches!(self.option.value, Value::Points(_) | Value::PointsGroups(_) | Value::IntsGroups(_))
            || self.def.gui_flags == "serialized";
        if !self.option.is_vector() || whole || self.base.len().is_none_or(|n| n == 0) {
            return Some(Some(Edit::Reset(self.base.clone())));
        }
        let mut reset = self.option.clone();
        let from = self.own.min(self.base.len()? - 1);
        Some(reset.set_at(self.base, self.slot, from).is_ok().then_some(Edit::Reset(reset)))
    }
    /// A box with several lines. Most have the whole width, below a row with the arrow and the editor.
    fn text_box(
        &self,
        ui: &mut Ui,
        draft: &mut Option<(Id, String)>,
        (height, named, sidebar, width): (f32, bool, bool, f32),
    ) -> Option<Edit> {
        let look = Look::of(ui);
        let all = if named { height + 4. } else { height + 41. };
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), all), Sense::hover());
        let ui = &mut ui.new_child(UiBuilder::new().max_rect(row));
        let mut commit = None;
        let (place, undo) = if named {
            let left = row.left() + lines::LEFT + width;
            let start = left + if sidebar { 16. } else { -3. };
            let room = Rect::from_min_max(row.min + vec2(lines::LEFT, 0.), pos2(left, row.bottom()));
            name(ui, room, self.name(), self.colour(), self.wiki, &self.hint);
            let end = if self.def.key == "filename_format" { 28. } else { 20. };
            let place = Rect::from_min_max(pos2(start, row.top() + 2.), pos2(row.right() - end, row.bottom() - 2.));
            (place, pos2(if sidebar { start - 9. } else { place.right() + 10. }, row.center().y))
        } else {
            let place = Rect::from_min_size(row.min + vec2(13., 36.), vec2(row.width() - 21., height));
            (place, row.min + vec2(42., 15.))
        };
        if let Some(reset) = self.reset(ui, Rect::from_center_size(undo, Vec2::splat(16.))) {
            commit = reset;
        }
        let serialized = self.def.gui_flags == "serialized";
        // `OptionsGroup::get_config_value`
        let original = match &self.option.value {
            Value::Strings(v) if serialized => match v.first().is_some_and(|first| !first.is_empty()) {
                true => v.iter().map(|item| format!("{item};")).collect(),
                false => String::new(),
            },
            _ => fields::text(self.option, self.slot)?,
        };
        if !named && self.def.key != "post_process" && !self.def.key.ends_with("notes") {
            let place = Rect::from_center_size(row.min + vec2(61., 15.), Vec2::splat(16.));
            let click = ui.interact(place.expand(3.), ui.id().with("edit"), Sense::click());
            click.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, self.cat.tr("Edit")));
            if let Some(icon) = self.extra.icons.get("edit") {
                icon.clone().paint_at(ui, place);
            }
            if click.tip(self.cat.tr("Edit Custom G-code")).clicked() {
                commit = Some(Edit::Code(original.clone()));
            }
        }
        let id = ui.id().with("value");
        let enabled = self.enabled && !self.def.readonly;
        let focus = ui.memory(|m| m.has_focus(id));
        let (fill, ink) = if enabled { (look.panel, look.text) } else { (look.disabled(), look.soft) };
        let line = if focus { look::TEAL } else { look.line };
        ui.painter().rect(place, 0., fill, Stroke::new(1., line), StrokeKind::Inside);
        ui.interact(place, id.with("hint"), Sense::hover()).tip(&self.hint).tip_disabled(&self.hint);
        let mut text = draft.as_ref().filter(|d| d.0 == id).map_or_else(|| original, |d| d.1.clone());
        let inner = place.shrink(2.);
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner));
        let area = ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).max_height(inner.height());
        let response = area.show(&mut child, |ui| {
            let mut layouter = |ui: &Ui, text: &dyn TextBuffer, wrap: f32| {
                let font = FontId::proportional(look::TEXT);
                let mut job = text::LayoutJob::simple(text.as_str().into(), font, ink, wrap);
                // The lines of the original are 18 apart.
                job.sections.iter_mut().for_each(|s| s.format.line_height = Some(18.));
                ui.fonts_mut(|f| f.layout_job(job))
            };
            let input = TextEdit::multiline(&mut text).layouter(&mut layouter).id(id).frame(false).interactive(enabled);
            ui.add(input.margin(Margin::ZERO).desired_width(inner.width()).min_size(inner.size()))
        });
        let response = response.inner;
        if response.changed() {
            *draft = Some((id, text.clone()));
        }
        if response.lost_focus() && draft.as_ref().is_some_and(|d| d.0 == id) {
            *draft = None;
            commit = Some(if serialized {
                let mut value = self.option.clone();
                let text = text.strip_suffix(';').unwrap_or(&text);
                let items = if text.is_empty() { Vec::new() } else { text.split(';').map(Into::into).collect() };
                value.value = Value::Strings(items);
                Edit::Reset(value)
            } else {
                Edit::Text(text)
            });
        }
        commit
    }
    /// A value to type, with arrows for whole numbers and a list for those with usual values.
    fn text(&self, ui: &mut Ui, draft: &mut Option<(Id, String)>, original: String) -> Option<Edit> {
        let (def, look, id) = (self.def, Look::of(ui), ui.id().with("value"));
        let mut commit = None;
        let percents = matches!(self.option.value, Value::Percent(_) | Value::Percents(_));
        let shown = if percents { original.trim_end_matches('%') } else { &original };
        let label = |i: usize| self.cat.tr(def.enum_labels.get(i).copied().unwrap_or(def.enum_values[i]));
        let known = def.enum_values.iter().position(|v| *v == shown);
        let shown = known.map_or(shown, label);
        let mut text = draft.as_ref().filter(|d| d.0 == id).map_or_else(|| shown.to_owned(), |d| d.1.clone());
        let field = ui.max_rect();
        let list = !def.enum_values.is_empty();
        let spin = matches!(self.option.value, Value::Int(_) | Value::Ints(_)) && !list;
        // The arrow of a list opens it. The rest of the field is for typing.
        let around = ui.interact(field, id.with("list"), if list { Sense::click() } else { Sense::hover() });
        let focus = ui.memory(|m| m.has_focus(id));
        let active = ui.is_enabled() && (focus || ui.rect_contains_pointer(field));
        let line = if active { look::TEAL } else { look.line };
        let (fill, ink) = if ui.is_enabled() { (look.panel, look.text) } else { (look.disabled(), look.soft) };
        ui.painter().rect(field, 0., fill, Stroke::new(1., line), StrokeKind::Inside);
        let unit = ui.painter().layout_no_wrap(self.cat.tr(def.sidetext).into(), FontId::proportional(12.), look.soft);
        let at = match () {
            _ if spin => pos2(field.right() - 4. - unit.size().x, field.center().y - unit.size().y / 2.),
            _ => field.right_bottom() - unit.size() - vec2(if list { 6. } else { 9. }, 5.),
        };
        ui.painter().galley(at.round(), unit, look.soft);
        let mut left = if list { 21. } else { 4. };
        if list {
            look::chevron(ui.painter(), pos2(field.left() + 11., field.center().y), look.soft);
            crate::controls::list(&around, |ui| {
                for (i, &v) in def.enum_values.iter().enumerate() {
                    if crate::controls::row(ui, known == Some(i), label(i)).clicked() {
                        commit = Some(Edit::Text(v.into()));
                    }
                }
            });
        }
        if spin && let Ok(number) = original.parse::<i32>() {
            left = 25.;
            let next = number.saturating_add(look::arrows(ui, field, id));
            if next != number && (def.min..=def.max).contains(&(next as f32)) {
                commit = Some(Edit::Text(next.to_string()));
            }
        }
        let entry = Rect::from_min_max(field.min + vec2(left, 0.), pos2(at.x - 2., field.max.y));
        let font = FontId::proportional(look::TEXT);
        let input = TextEdit::singleline(&mut text).id(id).frame(false).font(font).text_color(ink);
        let response = ui.put(entry, input.vertical_align(Align::Center).margin(Margin::ZERO));
        if response.changed() {
            *draft = Some((id, text.clone()));
        }
        if response.lost_focus() && draft.as_ref().is_some_and(|d| d.0 == id) {
            *draft = None;
            if !ui.input(|i| i.key_pressed(Key::Escape)) {
                let known = def.enum_values.iter().enumerate().find(|(i, _)| label(*i) == text);
                commit = Some(Edit::Text(known.map_or(text, |(_, v)| (*v).into())));
            }
        }
        commit
    }
}
/// The name of a row, which opens its page in the wiki.
pub fn name(ui: &mut Ui, room: Rect, text: &str, colour: Color32, wiki: &str, hint: &str) {
    let id = ui.id().with("label");
    let font = FontId::proportional(look::TEXT);
    let text = ui.painter().layout(text.into(), font, colour, room.width());
    let at = pos2(room.left(), room.center().y - text.size().y / 2.);
    let place = Rect::from_min_size(at, text.size());
    if wiki.is_empty() {
        ui.painter().galley(at, text, colour);
        ui.interact(place, id, Sense::hover()).tip(hint).tip_disabled(hint);
        return;
    }
    let url = crate::hints::wiki(wiki);
    let hint = if hint.is_empty() { url.clone() } else { format!("{url}\n\n{hint}") };
    let label = ui.interact(place, id, Sense::click()).tip(&hint).tip_disabled(&hint);
    if label.hovered() {
        // `draw_text`: teal, bold and underlined.
        let text = text.job.clone();
        let mut job = text::LayoutJob::default();
        job.wrap.max_width = room.width();
        let format = TextFormat {
            font_id: look::bold(ui, look::TEXT),
            color: look::TEAL,
            underline: Stroke::new(1., look::TEAL),
            ..Default::default()
        };
        job.append(&text.text, 0., format);
        let text = ui.painter().layout_job(job);
        ui.painter().galley(at, text, look::TEAL);
    } else {
        ui.painter().galley(at, text, colour);
    }
    if label.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        ui.ctx().open_url(OpenUrl::new_tab(url));
    }
}
/// `ColourPicker`: the colour in a grey button, or "Pick ..." without one. A right click clears it.
fn colour_button(ui: &mut Ui, value: &str, cat: &Language) -> Option<Edit> {
    let look = Look::of(ui);
    let (place, _) = ui.allocate_exact_size(vec2(144., 24.), Sense::hover());
    let rect = Rect::from_center_size(place.center(), vec2(124., 16.));
    let r = ui.interact(rect, ui.id().with("colour"), Sense::click());
    let text = format!("{} …", cat.tr("Pick"));
    r.widget_info(|| {
        WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), if value.is_empty() { &text } else { value })
    });
    let fill = if r.hovered() { look.home_button_hover() } else { look.home_button() };
    ui.painter().rect_filled(rect, 4., fill);
    if let Ok(colour) = Color32::from_hex(value) {
        ui.painter().rect_filled(rect, 0., colour);
    } else {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(look::TEXT), look.text);
    }
    if r.secondary_clicked() {
        return (!value.is_empty()).then(|| Edit::Text(String::new()));
    }
    r.clicked().then(|| Edit::Colour(value.into()))
}

impl App {
    pub fn extra(&mut self) -> Extra {
        if self.value_icons.is_empty() {
            let mut icons = HashMap::new();
            for (_, _, key) in crate::settings::fields("Process") {
                let values = PRINT_CONFIG.get(key).map_or(&[][..], |d| d.enum_values);
                for value in values {
                    if let Some(icon) = self.icon(&format!("param_{value}")) {
                        icons.insert(*value, icon.fit_to_exact_size(Vec2::splat(24.)));
                    }
                }
            }
            for name in ["edit", "inputbox_x", "inputbox_y"] {
                if let Some(icon) = self.icon(name) {
                    icons.insert(name, icon);
                }
            }
            self.value_icons = Rc::new(icons);
        }
        let Some(b) = &self.settings.bundle else { return Extra::default() };
        let filaments = (0..b.filament_names.len()).map(|i| {
            let preset = b.filaments.find(&b.filament_names[i]);
            let kind = preset.map_or(String::new(), |p| p.config.get_filament_type(0).1.into());
            (kind, b.is_mixed_filament(i))
        });
        let agent = if self.printer_kind(&self.editor.scene.config).0 { "bbl" } else { "orca" };
        let (icons, colours) = (self.value_icons.clone(), b.project_config.clone());
        Extra { icons, filaments: filaments.collect(), colours, agent }
    }
    pub fn apply_field(&mut self, mut change: Change, edit: Edit) {
        match edit {
            Edit::Code(text) => {
                let editor = crate::gcode_dialog::CodeEditor::new(text, change.key, &self.editor.scene.config);
                self.settings.code = Some((change, editor));
                return;
            }
            Edit::Plugin(ask) => return self.ask_plugin(change, ask),
            Edit::Configure(text) => {
                self.settings.plugin = Some(crate::plugin_fields::Open::Configure { change, text });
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
            Edit::Colour(value) => {
                match crate::colour::Picker::plain(&self.root, &mut self.desktop, &value) {
                    Ok(picker) => self.settings.colour = Some((change, Box::new(picker))),
                    Err(e) => self.message = e.to_string(),
                }
                return;
            }
            Edit::Reset(opt) => change.value = opt,
            Edit::Corrected(opt, text) => {
                self.settings.errors.push_back(crate::typed::error(&self.cat, self.tr(text)));
                change.value = opt;
            }
            Edit::Text(text) if change.key == "imex_mode_gcodes" => {
                if change.revision != self.editor.revision {
                    self.message = "Project changed while editing settings".into();
                } else {
                    self.change_modes(crate::modes_editor::Action::Template(change.index, text));
                }
                return;
            }
            Edit::Text(text) => return self.apply_typed(change, text, None),
        }
        self.finish_field(change);
    }
    /// Commits a checked text.
    pub fn finish_edit(&mut self, change: Change, text: &str) {
        self.check_reserved(change.key, text);
        self.finish_field(change);
    }
    /// `Tab::validate_custom_gcode`
    fn check_reserved(&mut self, key: &str, text: &str) {
        let code = PRINT_CONFIG.get(key).is_some_and(|d| lines::text_box(d).is_some_and(|b| !b.1));
        if !code || key == "post_process" || key.ends_with("notes") {
            return;
        }
        let bambu = self.printer_kind(&self.editor.scene.config).0;
        let found = orca_gcode::processor::scan::reserved_tags(text, 5, bambu);
        if found.is_empty() {
            return;
        }
        let one = "Following line %s contains reserved keywords.\nPlease remove it, or G-code visualization and print time estimation will be broken.";
        let many = "Following lines %s contain reserved keywords.\nPlease remove them, or G-code visualization and print time estimation will be broken.";
        let lines: String = std::iter::once(":\n".into()).chain(found.iter().map(|tag| format!(";{tag}\n"))).collect();
        let text = self.cat.plural(one, many, found.len() as u32).replacen("%s", &lines, 1);
        let mut groups = ["Printer", "Filament", "Process"].into_iter().flat_map(crate::settings::fields);
        let group = groups.find(|f| f.2 == key).map_or("", |f| f.1);
        let title = self.tr("Reserved keywords found in %1%").replace("%1%", self.cat.tr(group));
        self.settings.profiles.modal = Some(crate::profiles::Dialog::Note { title: title.into(), text, then: None });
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
                // One extruder is enough for a printer that feeds it several filaments.
                let config = &self.editor.scene.config;
                let several = config.floats("nozzle_diameter").is_some_and(|v| v.len() > 1);
                if change.key == "single_extruder_multi_material" && several && config.bool(change.key) == Some(true) {
                    self.change_extruders(1);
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
        self.typed_dialogs(ctx);
        self.dependency_dialog(ctx);
        self.plugin_field_dialog(ctx);
        if let Some((change, mut editor)) = self.settings.code.take() {
            let mut result = None;
            for name in crate::gcode_dialog::icon_names() {
                self.icon(name);
            }
            let margin = if editor.placeholder_key.is_some() { 10 } else { 20 };
            let modal = Modal::new(Id::new("gcode editor")).margin(margin).show(ctx, |ui| {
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
        if let Some((change, mut picker)) = self.settings.colour.take() {
            match picker.run(ctx, &self.cat, &mut self.desktop) {
                Ok(None) => self.settings.colour = Some((change, picker)),
                Ok(Some(chosen)) => {
                    if let Some([[r, g, b, _], ..]) = chosen.as_deref() {
                        self.apply_field(change, Edit::Text(format!("#{r:02X}{g:02X}{b:02X}")));
                    }
                }
                Err(e) => self.message = e.to_string(),
            }
        }
        if self.settings.errors.is_empty()
            && let Some((mut change, prompt)) = self.settings.pending.take()
        {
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
        let mut message = if prompt.parts.is_empty() { self.tr(prompt.text) } else { String::new() };
        for (text, values) in &prompt.parts {
            let mut text = self.tr(text);
            for value in values {
                let place = ["%d", "%s", "%1%"].into_iter().filter_map(|p| Some((text.find(p)?, p.len()))).min();
                if let Some((at, len)) = place {
                    text.replace_range(at..at + len, value);
                }
            }
            message += &text;
        }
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
        let buttons: Vec<_> = std::iter::once(yes).chain(no).map(|b| self.tr(b)).collect();
        let buttons: Vec<_> = buttons.iter().map(String::as_str).collect();
        let (title, logo) = (crate::edited::title(prompt.text), self.icon("exclamation"));
        let title = if title.is_empty() { self.tr("%s info").replace("%s", "Orca Slicer") } else { self.tr(title) };
        let answer =
            crate::release_dialogs::message_box(ctx, "configuration warning", (&title, &message), logo, &buttons);
        answer.map(|i| i == 0)
    }
}
