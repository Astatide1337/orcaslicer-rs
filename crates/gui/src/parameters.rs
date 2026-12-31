//! Parameter table and cross-preset search use the same scopes and validators as the sidebar.
use super::*;
use fields::{Change, Scope};
use orca_config::{Value, defs::PRINT_CONFIG};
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
#[derive(Clone, Copy)]
struct Column {
    part: bool,
    group: &'static str,
    key: &'static str,
    priority: u8,
    label: &'static str,
}

fn columns() -> impl Iterator<Item = Column> {
    include_str!("object_table.tsv").lines().map(|line| {
        let mut data = line.split('\t');
        Column {
            part: data.next() == Some("PART"),
            group: data.next().unwrap(),
            key: data.next().unwrap(),
            priority: data.next().unwrap().parse().unwrap(),
            label: data.next().unwrap_or_default(),
        }
    })
}

#[derive(Default)]
pub(super) struct Parameters {
    table: bool,
    search: bool,
    query: String,
    filter: String,
    group: &'static str,
}
fn matches_query(cat: &Language, q: &str, page: &str, group: &str, key: &str) -> bool {
    let Some(def) = PRINT_CONFIG.get(key) else { return false };
    let haystack =
        [key, def.label, cat.tr(def.label), cat.tr(page), cat.tr(group)].join(" ").replace('_', " ").to_lowercase();
    q.split_whitespace().all(|word| haystack.contains(&word.replace('_', " ").to_lowercase()))
}
impl Parameters {
    pub fn open_table(&mut self) {
        self.table = true;
    }
    pub fn open_search(&mut self) {
        self.search = true;
    }
}
impl App {
    /// `Plater::PopupObjectTable`
    pub(super) fn open_object_table(&mut self) {
        if self.editor.scene.config.floats("nozzle_diameter").is_some_and(|d| d.len() > 1) {
            let text = "Currently, the object configuration form cannot be used with a multiple-extruder printer.";
            let (title, text) = (self.tr("Not available"), self.tr(text));
            self.settings.errors.push_back(crate::typed::Message { title, text, logo: "exclamation" });
        } else {
            self.prepare.parameters.open_table();
        }
    }
    pub(super) fn parameters(&mut self, ui: &mut Ui) {
        let cat = &self.cat;
        let params = &mut self.prepare.parameters;
        if params.search {
            let mut picked = None;
            let mut target = None;
            let s = &self.editor.scene;
            let response = Modal::new(Id::new("search-all")).show(ui.ctx(), |ui| {
                crate::controls::title(ui, cat.tr("Search"));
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
                                .tip(cat.tr(def.tooltip))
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
        let extra = if self.prepare.parameters.table { self.extra() } else { Default::default() };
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
        Window::new(cat.tr("Object/Part Settings")).open(&mut params.table).default_size(vec2(850., 450.)).show(
            ctx,
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut params.group, "All", cat.tr("All"));
                    for group in ["Quality", "Strength", "Speed", "Support"] {
                        ui.selectable_value(&mut params.group, group, cat.tr(group));
                    }
                    ui.add(TextEdit::singleline(&mut params.filter).hint_text(cat.tr("Search")));
                });
                let mut fields: Vec<_> = columns()
                    .filter(|c| {
                        (c.group == params.group || params.group == "All" && SUMMARY[4..].contains(&c.key))
                            && (matches_query(cat, &params.filter, c.group, c.group, c.key)
                                || (!c.label.is_empty()
                                    && cat.tr(c.label).to_lowercase().contains(&params.filter.to_lowercase())))
                    })
                    .collect();
                if params.group == "All" {
                    fields.sort_by_key(|c| SUMMARY.iter().position(|v| *v == c.key));
                } else {
                    fields.sort_by_key(|c| c.priority);
                }
                ScrollArea::both().show(ui, |ui| {
                    Grid::new(("parameter-grid", params.group)).striped(true).show(ui, |ui| {
                        for name in ["Printable", "Plate", "Name", "Filament"] {
                            ui.strong(cat.tr(name));
                        }
                        for field in &fields {
                            let label = if field.label.is_empty() {
                                PRINT_CONFIG.get(field.key).unwrap().label
                            } else {
                                field.label
                            };
                            ui.strong(cat.tr(label));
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
                                let changed =
                                    ui.add_enabled(!is_part, Checkbox::without_text(&mut printable)).changed();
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
                                            crate::controls::row_value(ui, &mut filament, 0, cat.tr("Default"));
                                            for f in 1..=max_filaments {
                                                crate::controls::row_value(ui, &mut filament, f, f.to_string());
                                            }
                                        })
                                });
                                if changed || new_name != name || before != filament {
                                    metadata = Some((
                                        index,
                                        scope,
                                        new_name,
                                        printable,
                                        (before != filament).then_some(filament),
                                    ));
                                }
                                for column in &fields {
                                    let key = column.key;
                                    let (Some(def), Some(option), Some(base)) =
                                        (PRINT_CONFIG.get(key), c.get(key), parent.get(key))
                                    else {
                                        ui.label("—");
                                        continue;
                                    };
                                    if is_part && !column.part || !scope.allows(key) || !rules.visible(key) {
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
                                        own: index,
                                        enabled: rules.enabled(key),
                                        single_gantry: false,
                                        hint: crate::hints::text(cat, "Process", def, None),
                                        wiki: "",
                                        extra: &extra,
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
                                                simple: false,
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
            },
        );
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
#[test]
fn object_table_fields_match_supported_config_and_scope() {
    for column in columns() {
        assert!(PRINT_CONFIG.get(column.key).is_some(), "{}", column.key);
    }
    let see = |key| columns().find(|c| c.key == key).unwrap();
    assert!(!see("layer_height").part);
    assert!(see("wall_loops").part);
    assert_eq!(see("top_shell_layers").label, "Top solid layers");
    assert_eq!(see("brim_width").group, "Support");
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
}
