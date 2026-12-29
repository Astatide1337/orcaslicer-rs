//! Parameter table and cross-preset search use the same scopes and validators as the sidebar.
use super::*;
use fields::{Change, Scope};
use orca_config::{Value, defs::PRINT_CONFIG, enums::FilamentMapMode};
use orca_presets::Kind;
use widgets::Field;

#[derive(Default)]
pub(super) struct Parameters {
    table: bool,
    search: bool,
    query: String,
    filter: String,
    group: &'static str,
    mapping: Option<Mapping>,
}
struct Mapping {
    plate: usize,
    revision: u64,
    slots: Vec<i32>,
    count: usize,
}
impl Mapping {
    fn new(e: &Editor) -> Self {
        let s = &e.scene;
        let p = &s.plates.plates[s.current];
        let mut slots = p.get_real_filament_maps(&s.config).0.to_vec();
        slots.resize(s.config.strings("filament_colour").map_or(1, |c| c.len().max(1)), 1);
        let count = s.config.floats("nozzle_diameter").map_or(1, |v| v.len().max(1));
        for v in &mut slots {
            *v = (*v).clamp(1, count as i32);
        }
        Self { plate: s.current, revision: e.revision, slots, count }
    }
    fn apply(self, e: &mut Editor) -> Result<(), String> {
        if self.revision != e.revision {
            return Err("Project changed while editing settings".into());
        }
        e.edit(|s| {
            let p = &mut s.plates.plates[self.plate];
            p.config.insert("filament_map", Value::Ints(self.slots));
            p.config.insert("filament_map_mode", Value::Enum(FilamentMapMode::Manual as i32));
            Ok(())
        })
    }
}
fn matches_query(cat: &Language, q: &str, page: &str, group: &str, key: &str) -> bool {
    let Some(def) = PRINT_CONFIG.get(key) else { return false };
    let haystack =
        [key, def.label, cat.tr(def.label), cat.tr(page), cat.tr(group)].join(" ").replace('_', " ").to_lowercase();
    q.split_whitespace().all(|word| haystack.contains(&word.replace('_', " ").to_lowercase()))
}
impl App {
    pub(super) fn parameters(&mut self, ui: &mut Ui) {
        let cat = &self.cat;
        let params = &mut self.prepare.parameters;
        ui.horizontal(|ui| {
            if ui.button(cat.tr("Search")).clicked() {
                params.search = true;
                params.query.clone_from(&self.settings.query);
            }
            if ui
                .add_enabled(!self.editor.scene.model.objects.is_empty(), Button::new(cat.tr("Parameter table")))
                .clicked()
            {
                params.table = true;
            }
            if ui
                .add_enabled(
                    self.editor.scene.config.floats("nozzle_diameter").is_some_and(|v| v.len() > 1),
                    Button::new(cat.tr("Filament mapping")),
                )
                .clicked()
            {
                params.mapping = Some(Mapping::new(&self.editor));
            }
        });
        if let Some(mut mapping) = params.mapping.take() {
            let mut save = false;
            let r = Modal::new(Id::new("filament-map")).show(ui.ctx(), |ui| {
                ui.heading(cat.tr("Filament mapping"));
                for (i, slot) in mapping.slots.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("{} {}", cat.tr("Filament"), i + 1));
                        for n in 1..=mapping.count {
                            ui.selectable_value(slot, n as i32, format!("{} {n}", cat.tr("Extruder")));
                        }
                    });
                }
                ui.horizontal(|ui| {
                    save = ui.button(cat.tr("OK")).clicked();
                    if ui.button(cat.tr("Cancel")).clicked() {
                        ui.close();
                    }
                });
            });
            if save {
                if let Err(e) = mapping.apply(&mut self.editor) {
                    self.message = e;
                }
            } else if !r.should_close() {
                params.mapping = Some(mapping);
            }
        }
        if params.search {
            let mut picked = None;
            let response = Modal::new(Id::new("search-all")).show(ui.ctx(), |ui| {
                ui.heading(cat.tr("Search"));
                let input = ui.text_edit_singleline(&mut params.query);
                if !input.has_focus() && !input.lost_focus() {
                    input.request_focus();
                }
                ScrollArea::vertical().max_height(450.).show(ui, |ui| {
                    for tab in ["Printer", "Filament", "Process"] {
                        for (page, group, key) in settings::fields(tab) {
                            if !matches_query(cat, &params.query, page, group, key) {
                                continue;
                            }
                            let Some(def) = PRINT_CONFIG.get(key) else { continue };
                            if ui
                                .selectable_label(
                                    false,
                                    format!(
                                        "{} › {} › {} › {}",
                                        cat.tr(tab),
                                        cat.tr(page),
                                        cat.tr(group),
                                        cat.tr(def.label)
                                    ),
                                )
                                .on_hover_text(cat.tr(def.tooltip))
                                .clicked()
                            {
                                picked = Some((tab, page, key, def.mode));
                            }
                        }
                    }
                });
                if ui.button(cat.tr("Close")).clicked() {
                    ui.close();
                }
            });
            if let Some((tab, page, key, mode)) = picked {
                self.settings.tab = tab;
                self.settings.page = page;
                self.settings.scope = Scope::Global;
                self.settings.query = key.into();
                if mode > self.settings.mode {
                    self.settings.mode = mode;
                }
                params.search = false;
            } else if response.should_close() {
                params.search = false;
            }
        }
    }
    pub(super) fn parameter_table(&mut self, ctx: &Context, bambu: bool, wrapping: bool) {
        let params = &mut self.prepare.parameters;
        if !params.table {
            return;
        }
        if params.group.is_empty() {
            params.group = "Quality";
        }
        let s = &self.editor.scene;
        let cat = &self.cat;
        let mut action = None;
        Window::new(cat.tr("Parameter table")).open(&mut params.table).default_size(vec2(850., 450.)).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut last = "";
                for (page, _, _) in settings::fields("Process") {
                    if page != last {
                        ui.selectable_value(&mut params.group, page, cat.tr(page));
                        last = page;
                    }
                }
                ui.add(TextEdit::singleline(&mut params.filter).hint_text(cat.tr("Search")));
            });
            let mut keys = vec![];
            for (page, g, k) in settings::fields("Process") {
                if page == params.group && !keys.contains(&k) && matches_query(cat, &params.filter, page, g, k) {
                    keys.push(k);
                }
            }
            ScrollArea::both().show(ui, |ui| {
                Grid::new(("parameter-grid", params.group)).striped(true).show(ui, |ui| {
                    for o in &s.model.objects {
                        let rows = std::iter::once((Scope::Object(o.id), o.name.as_str()))
                            .chain(o.volumes.iter().map(|v| (Scope::Part(o.id, v.id), v.name.as_str())));
                        for (scope, name) in rows {
                            let Some((c, parent)) = scope.resolve(s) else { continue };
                            let rules = rules::process(&c, self.settings.variant, false, bambu, wrapping);
                            ui.label(if matches!(scope, Scope::Part(..)) {
                                format!("  ↳ {name}")
                            } else {
                                name.to_string()
                            });
                            for &key in &keys {
                                let (Some(def), Some(option), Some(base)) =
                                    (PRINT_CONFIG.get(key), c.get(key), parent.get(key))
                                else {
                                    ui.label("—");
                                    continue;
                                };
                                if !scope.allows(key) || !rules.visible(key) {
                                    ui.label("—");
                                    continue;
                                }
                                let index = if option.is_vector() {
                                    self.settings.variant.min(option.len().unwrap_or(1).saturating_sub(1))
                                } else {
                                    0
                                };
                                let field = Field {
                                    cat,
                                    def,
                                    option,
                                    base,
                                    slot: index,
                                    enabled: rules.enabled(key),
                                    single_gantry: false,
                                };
                                if let Some(edit) =
                                    ui.push_id((scope, key), |ui| field.draw(ui, &mut self.settings.draft)).inner
                                {
                                    action = Some((
                                        Change {
                                            revision: self.editor.revision,
                                            scope,
                                            kind: Kind::Process,
                                            index,
                                            key,
                                            value: option.clone(),
                                            bambu,
                                            wrapping,
                                            answers: Default::default(),
                                        },
                                        edit,
                                    ));
                                }
                            }
                            ui.end_row();
                        }
                    }
                });
            });
        });
        if let Some((change, edit)) = action {
            self.apply_field(change, edit);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mapping_and_undo() -> Result<(), String> {
        let mut e = Editor::default();
        e.scene.config.insert("filament_colour", Value::Strings(vec!["#000000".into(), "#ffffff".into()]));
        e.scene.config.insert("nozzle_diameter", Value::Floats(vec![0.4, 0.6]));
        let mut map = Mapping::new(&e);
        map.slots = vec![2, 1];
        map.apply(&mut e)?;
        assert_eq!(Mapping::new(&e).slots, [2, 1]);
        assert_eq!(e.scene.plates.plates[0].get_real_filament_map_mode(&e.scene.config).0, FilamentMapMode::Manual);
        e.command("undo")?;
        assert!(e.scene.plates.plates[0].config.ints("filament_map").is_none());
        Ok(())
    }
}
