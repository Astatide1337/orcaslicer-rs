//! Parameter table and cross-preset search use the same scopes and validators as the sidebar.
use super::*;
use fields::{Change, Scope};
use orca_config::{Value, defs::PRINT_CONFIG, enums::FilamentMapMode};
use orca_presets::Kind;
use widgets::Field;

const SUMMARY: [&str; 10] = [
    "printable",
    "plate_index",
    "name",
    "extruder",
    "layer_height",
    "wall_loops",
    "sparse_infill_density",
    "enable_support",
    "brim_type",
    "outer_wall_speed",
];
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
    mode: FilamentMapMode,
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
        Self { mode: p.get_real_filament_map_mode(&s.config).0, plate: s.current, revision: e.revision, slots, count }
    }
    fn apply(self, e: &mut Editor) -> Result<(), String> {
        if self.revision != e.revision {
            return Err("Project changed while editing settings".into());
        }
        e.edit(|s| {
            let p = &mut s.plates.plates[self.plate];
            if self.mode == FilamentMapMode::Manual {
                p.config.insert("filament_map", Value::Ints(self.slots));
            } else {
                p.config.remove("filament_map");
            }
            p.config.insert("filament_map_mode", Value::Enum(self.mode as i32));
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
                    Button::new(cat.tr("Filament grouping")),
                )
                .clicked()
            {
                params.mapping = Some(Mapping::new(&self.editor));
            }
        });
        if let Some(mut mapping) = params.mapping.take() {
            let mut save = false;
            let r = Modal::new(Id::new("filament-map")).show(ui.ctx(), |ui| {
                ui.heading(cat.tr("Filament grouping"));
                ui.horizontal_wrapped(|ui| {
                    for (name, mode) in [
                        ("Same as Global", FilamentMapMode::Default),
                        ("Auto", FilamentMapMode::AutoForFlush),
                        ("Custom", FilamentMapMode::Manual),
                    ] {
                        ui.selectable_value(&mut mapping.mode, mode, cat.tr(name));
                    }
                });
                if mapping.mode == FilamentMapMode::Manual {
                    for (i, slot) in mapping.slots.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(format!("{} {}", cat.tr("Filament"), i + 1));
                            for n in 1..=mapping.count {
                                ui.selectable_value(slot, n as i32, format!("{} {n}", cat.tr("Extruder")));
                            }
                        });
                    }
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
            let mut target = None;
            let s = &self.editor.scene;
            let response = Modal::new(Id::new("search-all")).show(ui.ctx(), |ui| {
                ui.heading(cat.tr("Search"));
                let input = ui.text_edit_singleline(&mut params.query);
                if !input.has_focus() && !input.lost_focus() {
                    input.request_focus();
                }
                ScrollArea::vertical().max_height(450.).show(ui, |ui| {
                    let q = params.query.trim().to_lowercase();
                    if !q.is_empty() {
                        for (plate, p) in s.plates.plates.iter().enumerate() {
                            let label = format!("{} {} {}", cat.tr("Plate"), plate + 1, p.name);
                            if label.to_lowercase().contains(&q) && ui.selectable_label(false, &label).clicked() {
                                target = Some((plate, None, Scope::Global));
                            }
                        }
                        for (i, o) in s.model.objects.iter().enumerate() {
                            let plate = s.plates.find_instance((i, 0)).unwrap_or(s.current);
                            if o.name.to_lowercase().contains(&q)
                                && ui.selectable_label(false, format!("{} › {}", cat.tr("Object"), o.name)).clicked()
                            {
                                target = Some((plate, Some(i), Scope::Object(o.id)));
                            }
                            for part in &o.volumes {
                                if part.name.to_lowercase().contains(&q)
                                    && ui
                                        .selectable_label(
                                            false,
                                            format!("{} › {} › {}", cat.tr("Part"), o.name, part.name),
                                        )
                                        .clicked()
                                {
                                    target = Some((plate, Some(i), Scope::Part(o.id, part.id)));
                                }
                            }
                        }
                    }
                    for tab in ["Printer", "Filament", "Process"] {
                        for (page, group, key) in settings::fields(tab) {
                            if !matches_query(cat, &params.query, page, group, key) {
                                continue;
                            }
                            let Some(def) = PRINT_CONFIG.get(key) else { continue };
                            if def.mode == orca_config::defs::Mode::Develop && def.mode > self.settings.mode {
                                continue;
                            }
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
            if let Some((plate, index, scope)) = target {
                let s = &mut self.editor.scene;
                s.current = plate;
                s.selected = index.into_iter().collect();
                s.focus = if let Scope::Part(_, v) = scope { Some(v) } else { None };
                self.fit = true;
                self.view = None;
                self.settings.scope = scope;
                self.settings.tab = "Process";
                self.settings.page = "Quality";
                self.settings.query.clear();
                params.search = false;
            } else if let Some((tab, page, key, mode)) = picked {
                self.settings.tab = tab;
                self.settings.page = page;
                self.settings.scope = Scope::Global;
                self.settings.query = key.into();
                if mode > self.settings.mode {
                    self.settings.mode = mode;
                    self.desktop.select_mode(mode);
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
            params.group = "All";
        }
        let s = &self.editor.scene;
        let cat = &self.cat;
        let mut action = None;
        let mut metadata = None;
        Window::new(cat.tr("Parameter table")).open(&mut params.table).default_size(vec2(850., 450.)).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut params.group, "All", cat.tr("All"));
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
                if (page == params.group || params.group == "All" && SUMMARY[4..].contains(&k))
                    && !keys.contains(&k)
                    && matches_query(cat, &params.filter, page, g, k)
                {
                    keys.push(k);
                }
            }
            if params.group == "All" {
                keys.sort_by_key(|k| SUMMARY.iter().position(|v| v == k));
            }
            ScrollArea::both().show(ui, |ui| {
                Grid::new(("parameter-grid", params.group)).striped(true).show(ui, |ui| {
                    for name in ["Printable", "Plate", "Name", "Filament"] {
                        ui.strong(cat.tr(name));
                    }
                    for key in &keys {
                        ui.strong(cat.tr(PRINT_CONFIG.get(key).unwrap().label));
                    }
                    ui.end_row();
                    for (index, o) in s.model.objects.iter().enumerate() {
                        let rows = std::iter::once((Scope::Object(o.id), o.name.as_str()))
                            .chain(o.volumes.iter().map(|v| (Scope::Part(o.id, v.id), v.name.as_str())));
                        for (scope, name) in rows {
                            let Some((c, parent)) = scope.resolve(s) else { continue };
                            let rules = rules::process(&c, self.settings.variant, false, bambu, wrapping);
                            let is_part = matches!(scope, Scope::Part(..));
                            let mut printable = tree::rows::printed(o);
                            let mut new_name = name.to_string();
                            let mut filament = c.int("extruder").unwrap_or(0);
                            let max_filaments =
                                s.config.strings("filament_colour").map_or(1, |v| v.len().max(1)) as i32;
                            let changed = ui.add_enabled(!is_part, Checkbox::without_text(&mut printable)).changed();
                            ui.label(if is_part {
                                String::new()
                            } else {
                                s.plates
                                    .find_instance((index, 0))
                                    .map_or_else(|| cat.tr("Outside").into(), |n| (n + 1).to_string())
                            });
                            let id = Id::new(("table-name", scope));
                            let mut draft =
                                ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| name.to_string());
                            let name_response = ui
                                .horizontal(|ui| {
                                    if is_part {
                                        ui.label("↳");
                                    }
                                    ui.add(TextEdit::singleline(&mut draft).id(id).desired_width(140.))
                                })
                                .inner;
                            if name_response.has_focus() {
                                ui.data_mut(|d| d.insert_temp(id, draft.clone()));
                            }
                            if name_response.lost_focus() {
                                ui.data_mut(|d| d.remove::<String>(id));
                                if !draft.trim().is_empty() && !ui.input(|i| i.key_pressed(Key::Escape)) {
                                    if tree::rows::invalid(&draft) {
                                        self.message = tree::rows::warning(cat);
                                    } else {
                                        new_name = draft;
                                    }
                                }
                            }
                            let before = filament;
                            ui.push_id(scope, |ui| {
                                ComboBox::from_id_salt("filament")
                                    .width(68.)
                                    .selected_text(if filament == 0 {
                                        cat.tr("Default").to_owned()
                                    } else {
                                        filament.to_string()
                                    })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut filament, 0, cat.tr("Default"));
                                        for f in 1..=max_filaments {
                                            ui.selectable_value(&mut filament, f, f.to_string());
                                        }
                                    })
                            });
                            if changed || new_name != name || before != filament {
                                metadata =
                                    Some((index, scope, new_name, printable, (before != filament).then_some(filament)));
                            }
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
                                    labels: crate::mode::Labels::new(&self.desktop, self.dark),
                                    system: None,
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
        if let Some((i, scope, name, printable, filament)) = metadata
            && let Err(e) = self.editor.edit(|s| {
                let obj = &mut s.model.objects[i];
                tree::rows::rename(obj, if let Scope::Part(_, id) = scope { Some(id) } else { None }, &name)?;
                let cfg = if let Scope::Part(_, id) = scope {
                    let v = obj.volumes.iter_mut().find(|v| v.id == id).ok_or("Missing part")?;
                    &mut v.config
                } else {
                    if tree::rows::printed(obj) != printable {
                        obj.printable = printable;
                        for inst in &mut obj.instances {
                            inst.printable = printable;
                        }
                    }
                    &mut obj.config
                };
                if let Some(n) = filament {
                    if n == 0 {
                        cfg.remove("extruder");
                    } else {
                        cfg.insert("extruder", Value::Int(n));
                    }
                }
                Ok(())
            })
        {
            self.message = e;
        }
        if let Some((change, edit)) = action {
            self.apply_field(change, edit);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_matches_translated_category_and_key() {
        let app = App::new(Path::new("."));
        assert!(matches_query(&app.cat, "quality height", "Quality", "Layer height", "layer_height"));
        assert!(matches_query(&app.cat, "layer_height", "Quality", "Layer height", "layer_height"));
        assert!(!matches_query(&app.cat, "strength height", "Quality", "Layer height", "layer_height"));
    }
    #[test]
    fn mapping_and_undo() -> Result<(), String> {
        let mut e = Editor::default();
        e.scene.config.insert("filament_colour", Value::Strings(vec!["#000000".into(), "#ffffff".into()]));
        e.scene.config.insert("nozzle_diameter", Value::Floats(vec![0.4, 0.6]));
        let mut map = Mapping::new(&e);
        map.mode = FilamentMapMode::Manual;
        map.slots = vec![2, 1];
        map.apply(&mut e)?;
        assert_eq!(Mapping::new(&e).slots, [2, 1]);
        assert_eq!(e.scene.plates.plates[0].get_real_filament_map_mode(&e.scene.config).0, FilamentMapMode::Manual);
        e.command("undo")?;
        assert!(e.scene.plates.plates[0].config.ints("filament_map").is_none());
        Ok(())
    }
}
