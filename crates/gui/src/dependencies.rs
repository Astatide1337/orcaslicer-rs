//! `Tab::compatible_widget_create`: the printers and processes that a filament works with.
use crate::{
    App,
    controls::{self, Modal},
    lines,
    look::{self, Look},
    widgets::{self, Edit, Field},
};
use eframe::egui::*;
use orca_config::{DynamicConfig, Value, defs::PRINT_CONFIG};
use orca_i18n::Language;
use orca_presets::Kind;

/// `MultiChoiceDialog` with its `CheckList`.
pub struct Choice {
    key: &'static str,
    items: Vec<(String, bool)>,
    filter: String,
    fresh: bool,
}
pub enum Action {
    /// Compatible with all, or no longer.
    All(&'static str, bool),
    Choose(&'static str),
    Condition(&'static str, Edit),
}
#[derive(Clone, Copy)]
pub enum Pick {
    All(bool),
    Visible(bool),
    Show(&'static str),
}
fn list_of(condition: &str) -> &str {
    condition.strip_suffix("_condition").unwrap_or(condition)
}
impl Choice {
    fn shown(&self, item: &(String, bool)) -> bool {
        match self.filter.to_lowercase().as_str() {
            "::sel" => item.1,
            "::nonsel" => !item.1,
            text => item.0.to_lowercase().contains(text),
        }
    }
    fn pick(&mut self, pick: Pick) {
        match pick {
            Pick::All(on) => self.items.iter_mut().for_each(|item| item.1 = on),
            Pick::Visible(on) => {
                let shown: Vec<_> = self.items.iter().map(|item| self.shown(item)).collect();
                for (item, _) in self.items.iter_mut().zip(shown).filter(|(_, shown)| *shown) {
                    item.1 = on;
                }
            }
            Pick::Show(filter) => self.filter = filter.into(),
        }
    }
    /// All of them are the same as no list.
    fn value(&self) -> Vec<String> {
        if self.items.iter().all(|item| item.1) {
            return Vec::new();
        }
        self.items.iter().filter(|item| item.1).map(|item| item.0.clone()).collect()
    }
    fn menu(&self, ui: &mut Ui, cat: &Language) -> Option<Pick> {
        let filtering = !self.filter.is_empty();
        let some = filtering && self.items.iter().any(|item| self.shown(item));
        let mut pick = None;
        for (text, enabled, what) in [
            ("Select All", !filtering, Pick::All(true)),
            ("Deselect All", !filtering, Pick::All(false)),
            ("Select visible", some, Pick::Visible(true)),
            ("Deselect visible", some, Pick::Visible(false)),
            ("Filter selected", true, Pick::Show("::sel")),
            ("Filter nonSelected", true, Pick::Show("::nonsel")),
        ] {
            if matches!(text, "Select visible" | "Filter selected") {
                ui.separator();
            }
            if ui.add_enabled(enabled, Button::new(cat.tr(text))).clicked() {
                pick = Some(what);
                ui.close();
            }
        }
        pick
    }
    fn show(&mut self, ui: &mut Ui, cat: &Language, icons: &[Option<Image<'static>>; 2]) -> Option<bool> {
        let look = Look::of(ui);
        let printers = self.key == "compatible_printers";
        controls::title(ui, cat.tr(if printers { "Compatible printers" } else { "Compatible process profiles" }));
        ui.set_width(330.);
        ui.spacing_mut().item_spacing.y = 4.;
        let small = look::TEXT * 13. / 14.;
        ui.label(RichText::new(cat.tr(if printers { "Select printers" } else { "Select profiles" })).size(small));
        ui.add_space(3.);
        let mut pick = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.;
            let words = self.filter.is_empty();
            let link = |ui: &Ui, text| {
                let font = FontId::proportional(small);
                ui.painter().layout_no_wrap(cat.tr(text).into(), font, look::TEAL).size().x
            };
            let used = 26. + if words { link(ui, "All") + link(ui, "None") + 20. } else { 0. };
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - used, 24.), Sense::hover());
            let id = ui.id().with("filter");
            let line = if ui.memory(|m| m.has_focus(id)) { look::TEAL } else { look.line };
            ui.painter().rect(rect, 0., look.panel, Stroke::new(1., line), StrokeKind::Inside);
            if let Some(icon) = &icons[0] {
                icon.clone().paint_at(ui, Rect::from_center_size(rect.left_center() + vec2(12., 0.), Vec2::splat(16.)));
            }
            let place = Rect::from_min_max(rect.min + vec2(24., 0.), rect.max - vec2(4., 0.));
            let edit =
                TextEdit::singleline(&mut self.filter).id(id).frame(false).hint_text(cat.tr("Type to filter..."));
            let edit = edit.font(FontId::proportional(small)).vertical_align(Align::Center).margin(Margin::ZERO);
            let edit = ui.put(place, edit);
            if std::mem::take(&mut self.fresh) {
                edit.request_focus();
            }
            for (text, on) in [("All", true), ("None", false)].into_iter().filter(|_| words) {
                let word = RichText::new(cat.tr(text)).size(small).color(look::TEAL);
                let word = ui.add(Label::new(word).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand);
                if word.clicked() {
                    pick = Some(Pick::All(on));
                }
            }
            let (rect, funnel) = ui.allocate_exact_size(Vec2::splat(16.), Sense::click());
            if let Some(icon) = &icons[1] {
                icon.clone().paint_at(ui, rect);
            }
            Popup::menu(&funnel).show(|ui| pick = self.menu(ui, cat).or(pick));
        });
        let height = (ui.ctx().content_rect().height() - 180.).min(332.);
        let (rect, area) = ui.allocate_exact_size(vec2(330., height), Sense::click());
        ui.painter().rect_stroke(rect, 0., Stroke::new(1., look.line), StrokeKind::Inside);
        Popup::context_menu(&area).show(|ui| pick = self.menu(ui, cat).or(pick));
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink(1.)));
        let shown: Vec<_> = (0..self.items.len()).filter(|&i| self.shown(&self.items[i])).collect();
        if shown.is_empty() {
            let text = match self.filter.as_str() {
                "::sel" => "No selected items...",
                "::nonsel" => "All items selected...",
                _ => "No matching items...",
            };
            child.vertical_centered(|ui| ui.label(RichText::new(cat.tr(text)).size(small)));
        }
        child.spacing_mut().item_spacing.y = 0.;
        ScrollArea::vertical().auto_shrink([false, false]).show_rows(&mut child, 27., shown.len(), |ui, range| {
            for &i in &shown[range] {
                ui.horizontal(|ui| {
                    ui.set_height(27.);
                    ui.add_space(5.);
                    let (name, on) = &mut self.items[i];
                    controls::tick(ui, on, name.as_str());
                });
            }
        });
        if let Some(pick) = pick {
            self.pick(pick);
        }
        controls::answers(ui, |ui| {
            if controls::main(ui, true, cat.tr("OK")).clicked() {
                return Some(true);
            }
            controls::other(ui, true, cat.tr("Cancel")).clicked().then_some(false)
        })
    }
}
/// A row of the page: the list with its checkbox and button, or the condition.
pub fn row(
    ui: &mut Ui,
    key: &'static str,
    (own, saved): (&DynamicConfig, Option<&DynamicConfig>),
    cat: &Language,
    rest: (crate::mode::Labels, &widgets::Extra, (Option<&str>, &[&str])),
    draft: &mut Option<(Id, String)>,
) -> Option<Action> {
    let def = PRINT_CONFIG.get(key)?;
    let fallback = def.default_option();
    let option = own.get(key).unwrap_or(&fallback);
    let all = own.strings(list_of(key)).is_none_or(<[_]>::is_empty) && rest.2.0 != Some(list_of(key));
    let label = cat.tr(def.label);
    let (row, name, mut place) = lines::single(ui, false, (240., 0.), key == list_of(key), label);
    let ui = &mut ui.new_child(UiBuilder::new().max_rect(row));
    if key != list_of(key) {
        place = lines::widen(key, row, place);
        let free = !rest.2.1.contains(&list_of(key));
        let why =
            cat.tr("Select \"All\" to edit the compatibility condition instead of using an explicit profile list.");
        let hint = crate::hints::text(cat, "Filament", def, None);
        let field = Field {
            labels: rest.0,
            system: saved.and_then(|c| c.get(key)),
            cat,
            def,
            option,
            base: saved.and_then(|c| c.get(key)).unwrap_or(&fallback),
            slot: 0,
            own: 0,
            enabled: free,
            single_gantry: false,
            hint: if free { hint } else { cat.tr("Disabled: %1%").replacen("%1%", why, 1) + "\n\n" + &hint },
            wiki: crate::hints::DETAILS.get(&("Filament", key)).map_or("", |d| d.wiki),
            extra: rest.1,
        };
        widgets::name(ui, name, label, field.colour(), field.wiki, &field.hint);
        return field.draw_at(ui, draft, None, "", place).map(|edit| Action::Condition(key, edit));
    }
    widgets::name(ui, name, label, Look::of(ui).text, "", "");
    let place = Rect::from_min_max(place.field.min - vec2(1.5, 0.), row.max);
    let ui = &mut ui.new_child(UiBuilder::new().max_rect(place).layout(Layout::left_to_right(Align::Center)));
    let mut on = all;
    let box_ = look::check(ui, &mut on);
    ui.spacing_mut().item_spacing.x = 0.;
    ui.add_space(-3.);
    let word = ui.add(Label::new(cat.tr("All")).sense(Sense::click()));
    let mut action = (box_.changed() || word.clicked()).then_some(Action::All(key, !all));
    ui.add_space(14.);
    if controls::set(ui, !all, cat).clicked() {
        action = Some(Action::Choose(key));
    }
    action
}
impl App {
    pub fn change_dependency(&mut self, kind: Kind, action: Action) {
        let Some(b) = &mut self.settings.bundle else { return };
        let Some(edited) = b.collection(kind).edited.as_ref() else { return };
        if let Action::All(key, on) = action {
            self.settings.locked.retain(|locked| *locked != key);
            self.settings.locked.extend((!on).then_some(key));
        }
        let (key, value) = match action {
            // Nothing is listed yet, so only the button works.
            Action::All(key, false) => return self.settings.unlisted = Some(key),
            Action::Choose(key) => {
                let current = edited.config.strings(key).unwrap_or_default();
                let other = if key == "compatible_printers" { Kind::Machine } else { Kind::Process };
                let names = b.collection(other).presets.values().map(|p| p.name.clone());
                let items = names.map(|name| (name.clone(), current.contains(&name))).collect();
                self.settings.choice = Some(Choice { key, items, filter: String::new(), fresh: true });
                return;
            }
            Action::All(key, true) => (key, Value::Strings(Vec::new())),
            Action::Condition(key, Edit::Text(text)) => (key, Value::String(text)),
            Action::Condition(key, _) => {
                let saved = b.collection(kind).find(&edited.name).and_then(|p| p.config.string(key));
                (key, Value::String(saved.unwrap_or_default().into()))
            }
        };
        self.settings.unlisted = None;
        self.set_dependency(kind, key, value);
    }
    fn set_dependency(&mut self, kind: Kind, key: &'static str, value: Value) {
        let Some(b) = &mut self.settings.bundle else { return };
        if let Some(p) = b.collection_mut(kind).edited.as_mut() {
            p.config.insert(key, value);
        }
        if let Err(e) = self.refresh_profiles() {
            self.message = e.to_string();
        }
    }
    pub fn dependency_dialog(&mut self, ctx: &Context) {
        let Some(mut choice) = self.settings.choice.take() else { return };
        let icons = [self.icon("search"), self.icon("filter")];
        let modal = Modal::new(Id::new("compatible presets")).margin(10);
        let modal = modal.show(ctx, |ui| choice.show(ui, &self.cat, &icons));
        match modal.inner.or(modal.should_close().then_some(false)) {
            Some(true) => {
                self.settings.unlisted = None;
                self.set_dependency(Kind::Filament, choice.key, Value::Strings(choice.value()));
            }
            Some(false) => {}
            None => self.settings.choice = Some(choice),
        }
    }
}
#[test]
fn a_choice_filters_and_leaves_a_full_list_empty() {
    let items = ["K1 0.4", "K1 0.6", "Ender 3"].map(|name| (name.to_owned(), false)).to_vec();
    let mut c = Choice { key: "compatible_printers", items, filter: "k1".into(), fresh: false };
    c.pick(Pick::Visible(true));
    assert_eq!(c.value(), ["K1 0.4", "K1 0.6"]);
    c.pick(Pick::Show("::nonsel"));
    assert_eq!(c.items.iter().filter(|item| c.shown(item)).count(), 1);
    c.pick(Pick::All(true));
    assert!(c.value().is_empty());
}
