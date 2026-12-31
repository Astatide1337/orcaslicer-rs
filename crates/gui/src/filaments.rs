//! Multi-material rows and flushing volumes. The matrix is nozzle-major,
//! then source and destination material, as in PresetBundle::resize_flush.
use crate::App;
use crate::controls::{Modal, Tip};
use crate::mixed_dialog::{self, MAX_SLOTS, SLOT_KEYS};
use eframe::egui::*;
use orca_config::Value;
use orca_model::custom_gcode::{Item, Type};
use orca_presets::{PresetBundle, Result};

pub fn resize(b: &mut PresetBundle, add: bool) -> Result<()> {
    let n = b.filament_names.len();
    let machine = &b.printers.edited.as_ref().ok_or("No preset selected")?.config;
    let nozzles = machine.floats("nozzle_diameter").map_or(1, |v| v.len().max(1));
    let required = if machine.bool("single_extruder_multi_material") == Some(false) { nozzles } else { 1 };
    if add {
        let last = b
            .filament_names
            .iter()
            .enumerate()
            .rfind(|(i, _)| !b.is_mixed_filament(*i))
            .ok_or("Select a filament")?
            .1
            .clone();
        b.filament_names.push(last);
    } else {
        if n <= required {
            return Err("At least one filament per extruder is required".into());
        }
        b.filament_names.pop();
        if !b.filament_names.contains(&b.filaments.selected()?.name) {
            b.filaments.select(&b.filament_names[0], true)?;
        }
    }
    let count = b.filament_names.len();
    for key in SLOT_KEYS {
        if let Some(opt) = b.project_config.get_mut(key).filter(|o| o.len() == Some(n)) {
            opt.resize(count, None)?;
        }
    }
    b.resize_flush(nozzles, (!add).then_some(n - 1));
    Ok(())
}

pub fn physical_end(b: &PresetBundle) -> usize {
    (0..b.filament_names.len()).rfind(|&i| !b.is_mixed_filament(i)).map_or(0, |i| i + 1)
}

/// Add physical material before virtual slots so C++ project indices stay valid.
pub fn insert_physical(b: &mut PresetBundle, color: String, preset: Option<&str>) -> Result<usize> {
    let n = b.filament_names.len();
    let at = physical_end(b);
    resize(b, true)?;
    if let Some(preset) = preset {
        b.filament_names[n] = preset.into();
    }
    b.filament_names[at..].rotate_right(1);
    let c = &mut b.project_config;
    for (key, value) in [
        ("filament_colour", color.clone()),
        ("filament_colour_type", "1".into()),
        ("filament_multi_colour", color),
        ("filament_mixed_components", String::new()),
        ("filament_mixed_sublayer_ratios", String::new()),
        ("filament_mixed_gradient_range", String::new()),
        ("filament_mixed_gradient_curve", String::new()),
    ] {
        mixed_dialog::put_string(c, key, n, value);
    }
    for key in ["filament_is_mixed", "filament_mixed_gradient", "filament_mixed_gradient_per_part"] {
        mixed_dialog::put_flag(c, key, n, false);
    }
    for (key, value) in [("filament_map", 1), ("filament_volume_map", 0), ("filament_nozzle_map", 0)] {
        let mut values = c.ints(key).unwrap_or_default().to_vec();
        values.resize(n + 1, value);
        values[n] = value;
        c.insert(key, Value::Ints(values));
    }
    for key in SLOT_KEYS {
        let Some(opt) = c.get_mut(key).filter(|opt| opt.len() == Some(n + 1)) else { continue };
        let old = opt.clone();
        opt.set_at(&old, at, n)?;
        for i in at + 1..=n {
            opt.set_at(&old, i, i - 1)?;
        }
    }
    let count = n + 1;
    let previous = |i| if i == at { n } else { i - usize::from(i > at) };
    if let Some(values) = c.floats("flush_volumes_vector").filter(|v| v.len() == 2 * count) {
        let pairs = (0..count).flat_map(|i| values[2 * previous(i)..2 * previous(i) + 2].iter().copied()).collect();
        c.insert("flush_volumes_vector", Value::Floats(pairs));
    }
    if let Some(values) = c.floats("flush_volumes_matrix") {
        let matrix = values
            .chunks_exact(count * count)
            .flat_map(|matrix| {
                (0..count).flat_map(move |i| (0..count).map(move |j| matrix[previous(i) * count + previous(j)]))
            })
            .collect();
        c.insert("flush_volumes_matrix", Value::Floats(matrix));
    }
    Ok(at)
}

/// `Plater::get_next_color_for_filament`
const COLOURS: [&str; 16] = [
    "#00C1AE", "#F4E2C1", "#ED1C24", "#00FF7F", "#F26722", "#FFEB31", "#7841CE", "#115877", "#ED1E79", "#2EBDEF",
    "#345B2F", "#800080", "#FA8173", "#800000", "#F7B763", "#A4C41E",
];
impl App {
    pub(super) fn next_colour(&mut self) -> String {
        let next = &mut self.settings.profiles.colours;
        *next += 1;
        COLOURS[(*next - 1) % COLOURS.len()].into()
    }
    /// `Sidebar::auto_calc_flushing_volumes` for one filament or all, unless the setting is none of the given ones.
    pub(super) fn auto_flush(&mut self, when: &[&str], slot: Option<usize>, nozzle: Option<usize>) -> Result<()> {
        let mode = self.desktop.text("auto_calculate_flush");
        if !when.is_empty() && !when.contains(&if mode.is_empty() { "all" } else { mode }) {
            return Ok(());
        }
        let Some(b) = self.settings.bundle.as_mut() else { return Ok(()) };
        let colors = b.project_config.strings("filament_colour").unwrap_or_default().to_vec();
        let old = b.project_config.floats("flush_volumes_matrix").unwrap_or_default().to_vec();
        let n = colors.len();
        if n == 0 || old.len() % (n * n) != 0 {
            return Ok(());
        }
        let mut values = old.clone();
        recalculate(&self.root, &self.editor.scene.config, &colors, &mut values);
        for (i, value) in values.iter_mut().enumerate() {
            let (extruder, from, to) = (i / (n * n), i / n % n, i % n);
            if slot.is_some_and(|slot| slot != from && slot != to) || nozzle.is_some_and(|k| k != extruder) {
                *value = old[i];
            }
        }
        if values == old {
            return Ok(());
        }
        b.project_config.insert("flush_volumes_matrix", Value::Floats(values));
        self.refresh_profiles()
    }
    /// The numbered colour of a filament. A click changes the colour.
    pub fn swatch(&mut self, ui: &mut Ui, i: usize) {
        let Some(b) = self.settings.bundle.as_mut() else { return };
        if i >= b.filament_names.len() {
            return;
        }
        let swatch = crate::colour::numbered(ui, &b.project_config, i);
        if swatch.tip(format!("{} {}", self.cat.tr("Filament"), i + 1)).clicked() {
            let revision = self.editor.revision;
            match crate::colour::Picker::open(&self.root, &mut self.desktop, &b.project_config, i, revision) {
                Ok(picker) => self.settings.profiles.picker = Some(picker),
                Err(e) => self.message = e.to_string(),
            }
        }
    }
    /// Adds a filament or removes the last one.
    pub fn change_filaments(&mut self, add: bool) {
        let Some(b) = self.settings.bundle.as_mut() else { return };
        let n = b.filament_names.len();
        if if add { n >= MAX_SLOTS } else { n < 2 } {
            return;
        }
        if !add && b.is_mixed_filament(n - 1) {
            self.delete_filament(n - 1, None);
            return;
        }
        let result = if add {
            let slot = physical_end(b);
            let mixed = (0..n).any(|i| b.is_mixed_filament(i));
            let colour = self.next_colour();
            let insert = |b: &mut PresetBundle| insert_physical(b, colour.clone(), None).map(|_| ());
            let added = if mixed {
                self.change_mix(insert, None)
            } else {
                insert(self.settings.bundle.as_mut().unwrap()).and_then(|()| self.refresh_profiles())
            };
            added.and_then(|()| self.auto_flush(&[], Some(slot), None))
        } else {
            let resized = resize(b, false);
            self.settings.profiles.filament = self.settings.profiles.filament.min(b.filament_names.len() - 1);
            resized.and_then(|()| self.refresh_profiles())
        };
        if let Err(e) = result {
            self.message = e.to_string();
        }
    }
    /// `TabPrinter::extruders_count_changed`: a printer with several tools has a filament for each.
    pub fn change_extruders(&mut self, count: usize) {
        if let Err(e) = self.set_extruders(count) {
            self.message = e.to_string();
        }
    }
    pub fn set_extruders(&mut self, count: usize) -> Result<()> {
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        let machine = &mut b.printers.edited.as_mut().ok_or("No preset selected")?.config;
        machine.set_num_extruders(count)?;
        let shared = machine.bool("single_extruder_multi_material") == Some(true);
        if let Some(volumes) = machine.get("default_nozzle_volume_type").cloned() {
            b.project_config.insert("nozzle_volume_type", volumes);
        }
        b.resize_flush(count, None);
        self.refresh_profiles()?;
        let physical = |app: &Self| app.settings.bundle.as_ref().map_or(0, physical_end);
        while !shared && physical(self) != count {
            let before = physical(self);
            if before < count {
                self.change_filaments(true);
            } else {
                self.delete_filament(before - 1, None);
            }
            if physical(self) == before {
                break;
            }
        }
        Ok(())
    }
    pub fn filament_controls(&mut self, ui: &mut Ui) {
        let Some(b) = self.settings.bundle.as_mut() else { return };
        let mut changed = false;
        let colours = b.project_config.strings("filament_colour").unwrap_or_default().to_vec();
        if let Some(mut picker) = self.settings.profiles.picker.take() {
            match picker.show(ui.ctx(), &self.cat, &mut self.desktop, &mut b.project_config, self.editor.revision) {
                Ok(None) => self.settings.profiles.picker = Some(picker),
                Ok(Some(applied)) => changed = applied,
                Err(e) => self.message = e.to_string(),
            }
        }
        if changed {
            let now = b.project_config.strings("filament_colour").unwrap_or_default();
            let slot = (0..now.len()).find(|&i| colours.get(i) != now.get(i));
            let done = self.refresh_profiles().and_then(|()| match slot {
                Some(_) => self.auto_flush(&["all", "color change"], slot, None),
                None => Ok(()),
            });
            if let Err(e) = done {
                self.message = e.to_string();
            }
        }
    }
    /// `is_flush_config_modified`
    pub fn flush_changed(&mut self) -> bool {
        let revision = self.editor.revision;
        if let Some((_, changed)) = self.settings.profiles.flush_changed.filter(|known| known.0 == revision) {
            return changed;
        }
        let c = &self.editor.scene.config;
        let multiplied = c.floats("flush_multiplier").is_some_and(|v| v.iter().any(|m| *m != 1.));
        let given = c.floats("flush_volumes_matrix").unwrap_or_default();
        let mut usual = given.to_vec();
        recalculate(&self.root, c, c.strings("filament_colour").unwrap_or_default(), &mut usual);
        let changed = multiplied || usual != given;
        self.settings.profiles.flush_changed = Some((revision, changed));
        changed
    }
    pub fn flush_dialog(&mut self, ctx: &Context) {
        if !self.settings.profiles.flush {
            return;
        }
        let Some(b) = self.settings.bundle.as_mut() else { return };
        let n = b.filament_names.len();
        if n == 0 {
            return;
        }
        let Some(matrix) = b.project_config.floats("flush_volumes_matrix") else { return };
        let mut values = ctx
            .data_mut(|d| d.get_temp::<Vec<f64>>(Id::new("pending flush")))
            .filter(|v| v.len() == matrix.len())
            .unwrap_or_else(|| matrix.to_vec());
        let colors = b.project_config.strings("filament_colour").unwrap_or_default();
        let multiplier_id = Id::new("flush-multipliers");
        let mut multipliers = ctx
            .data_mut(|d| d.get_temp::<Vec<f64>>(multiplier_id))
            .unwrap_or_else(|| b.project_config.floats("flush_multiplier").unwrap_or_default().to_vec());
        multipliers.resize(values.len() / (n * n), 1.);
        let mut answer = None;
        let modal = Modal::new(Id::new("flush")).show(ctx, |ui| {
            crate::controls::title(ui, self.cat.tr("Flushing volumes"));
            if ui.add_enabled(colors.len() == n, Button::new(self.cat.tr("Re-calculate"))).clicked() {
                recalculate(&self.root, &self.editor.scene.config, colors, &mut values);
            }
            ScrollArea::both().max_height(430.).max_width(640.).show(ui, |ui| {
                for (i, m) in values.chunks_exact_mut(n * n).enumerate() {
                    ui.label(format!("{} {} (mm³)", self.cat.tr("Extruder"), i + 1));
                    ui.horizontal(|ui| {
                        ui.label(self.cat.tr("Multiplier"));
                        ui.add(DragValue::new(&mut multipliers[i]).speed(0.01).range(0.0..=3.));
                    });
                    Grid::new(("matrix", i)).show(ui, |ui| {
                        ui.label("↘");
                        for j in 0..n {
                            ui.label((j + 1).to_string());
                        }
                        ui.end_row();
                        for (from, row) in m.chunks_exact_mut(n).enumerate() {
                            ui.label((from + 1).to_string());
                            for (to, v) in row.iter_mut().enumerate() {
                                ui.add_enabled(from != to, DragValue::new(v).range(0.0..=999.));
                            }
                            ui.end_row();
                        }
                    });
                }
            });
            crate::controls::answers(ui, |ui| {
                if crate::controls::main(ui, true, self.cat.tr("OK")).clicked() {
                    answer = Some(true);
                }
                if crate::controls::other(ui, true, self.cat.tr("Cancel")).clicked() {
                    answer = Some(false);
                }
            });
        });
        if modal.should_close() {
            answer = Some(false)
        }
        let id = Id::new("pending flush");
        if let Some(save) = answer {
            self.settings.profiles.flush = false;
            ctx.data_mut(|d| {
                d.remove::<Vec<f64>>(id);
                d.remove::<Vec<f64>>(multiplier_id);
            });
            if save {
                b.project_config.insert("flush_multiplier", Value::Floats(multipliers));
                b.project_config.insert("flush_volumes_matrix", Value::Floats(values));
                if let Err(e) = self.refresh_profiles() {
                    self.message = e.to_string();
                }
            }
        } else {
            ctx.data_mut(|d| {
                d.insert_temp(id, values);
                d.insert_temp(multiplier_id, multipliers);
            });
        }
    }
}

/// Sidebar::auto_calc_flushing_volumes_internal. Matrix rows are source filaments.
fn recalculate(root: &std::path::Path, c: &orca_config::DynamicConfig, colors: &[String], values: &mut [f64]) {
    use orca_config::flush::{FLUSH_VOLUME_TO_SUPPORT, FlushVolumes, MIN_FLUSH_VOLUME_FROM_SUPPORT, parse_color4};
    let n = colors.len();
    if n == 0 {
        return;
    }
    let colors: Vec<_> = colors.iter().map(|v| parse_color4(v)).collect();
    let support = |i: usize| c.bools("filament_is_support").and_then(|v| v.get(i)) == Some(&1);
    let mixed = |i: usize| c.bools("filament_is_mixed").and_then(|v| v.get(i)) == Some(&1);
    for (nozzle, m) in values.chunks_exact_mut(n * n).enumerate() {
        let min = c.min_flush_volumes(nozzle);
        let dataset = c.ints("nozzle_flush_dataset").and_then(|v| v.get(nozzle)).copied().unwrap_or_default();
        let calculator = FlushVolumes::new(root, dataset);
        for (from, row) in m.chunks_exact_mut(n).enumerate() {
            for (to, value) in row.iter_mut().enumerate() {
                if from == to || mixed(from) || mixed(to) {
                    continue;
                }
                *value = if support(to) {
                    FLUSH_VOLUME_TO_SUPPORT
                } else {
                    let volume =
                        calculator.volume(colors[from], colors[to], min.get(from).copied().unwrap_or_default());
                    if support(from) { volume.max(MIN_FLUSH_VOLUME_FROM_SUPPORT) } else { volume }
                }
                .into();
            }
        }
    }
}
fn remove_slot(b: &mut PresetBundle, slot: usize) -> Result<()> {
    let n = b.filament_names.len();
    if slot >= n || !b.is_mixed_filament(slot) && physical_end(b) < 2 {
        return Err("The filament no longer exists".into());
    }
    let nozzles = b.printers.selected()?.config.floats("nozzle_diameter").map_or(1, |v| v.len().max(1));
    let c = &mut b.project_config;
    for key in SLOT_KEYS {
        let Some(option) = c.get_mut(key) else { continue };
        let Some(len) = option.len().filter(|&len| slot < len) else { continue };
        let old = option.clone();
        for i in slot..len - 1 {
            option.set_at(&old, i, i + 1)?;
        }
        option.resize(len - 1, None)?;
    }
    let flags = c.bools("filament_is_mixed").unwrap_or_default().to_vec();
    if let Some(option) = c.get_mut("filament_mixed_components")
        && let Value::Strings(components) = &mut option.value
    {
        orca_config::mixer::remap_mixed_components_on_delete(&flags, components, slot as u32 + 1);
    }
    if let Some(option) = c.get_mut("flush_volumes_vector")
        && let Value::Floats(pairs) = &mut option.value
        && pairs.len() >= 2 * (slot + 1)
    {
        pairs.drain(2 * slot..2 * slot + 2);
    }
    b.filament_names.remove(slot);
    b.resize_flush(nozzles, Some(slot));
    Ok(())
}

/// Tool changes at layers follow their filament. Those of a deleted one go (`on_filaments_delete`).
pub(super) fn move_tool_changes(
    model: &mut orca_model::Model,
    deleted: Option<usize>,
    moves: &std::collections::BTreeMap<usize, usize>,
) {
    for info in model.plates_custom_gcodes.values_mut() {
        let change = |item: &Item| item.kind == Type::ToolChange;
        info.gcodes.retain(|item| !change(item) || deleted.is_none_or(|slot| item.extruder != slot as u32 + 1));
        for item in info.gcodes.iter_mut().filter(|item| change(item) && item.extruder > 0) {
            if let Some(slot) = moves.get(&(item.extruder as usize - 1)) {
                item.extruder = *slot as u32 + 1;
            }
        }
    }
}

/// `update_filament_values_for_items_when_delete_filament` for what has no part of its own in the list.
fn move_slots(object: &mut orca_model::ModelObject, deleted: usize, replacement: Option<usize>) {
    let deleted = deleted as i32 + 1;
    let after = |id: i32| if id > deleted { id - 1 } else { id };
    for key in ["support_filament", "support_interface_filament"] {
        match object.config.int(key) {
            Some(id) if id == deleted => _ = object.config.remove(key),
            Some(id) => object.config.insert(key, Value::Int(after(id))),
            None => {}
        }
    }
    for range in object.layer_config_ranges.configs_mut() {
        if let Some(id) = range.int("extruder") {
            let to = if id == deleted { replacement.map_or(0, |slot| slot as i32 + 1) } else { after(id) };
            range.insert("extruder", Value::Int(to));
        }
    }
}

/// The colours of the mixes follow those of their filaments (`Sidebar::update_mixed_filament_list`).
pub(super) fn blend_mixes(b: &mut PresetBundle) {
    let materials: Vec<_> =
        mixed_dialog::materials(b).iter().map(|m| (m.id, m.color.to_owned(), m.kind.to_owned())).collect();
    for slot in (0..b.filament_names.len()).filter(|&slot| b.is_mixed_filament(slot)).collect::<Vec<_>>() {
        let recipe = crate::mixed_sidebar::Recipe::read(&b.project_config, slot);
        let parts = recipe.components.iter().map(|(id, share)| Some((materials.iter().find(|m| m.0 == *id)?, *share)));
        let Some(parts) = parts.collect::<Option<Vec<_>>>().filter(|parts| parts.len() > 1) else { continue };
        if parts.iter().any(|(m, _)| m.2 != parts[0].0.2) {
            continue;
        }
        let (colors, shares): (Vec<_>, Vec<_>) = parts.into_iter().map(|(m, share)| (m.1.clone(), share)).unzip();
        let color = orca_config::mixer::blend_color_multi(&colors, &shares);
        if mixed_dialog::text(&b.project_config, "filament_colour", slot) != color {
            for key in ["filament_colour", "filament_multi_colour"] {
                mixed_dialog::put_string(&mut b.project_config, key, slot, color.clone());
            }
        }
    }
}

/// What a dialog asks before filaments go.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Question {
    AllMixes,
    /// The first filament is a part of the second one, a mix.
    Merge(usize, usize),
}

impl App {
    /// Commit the project config and any moved assignments in one scene edit.
    fn change_mix(
        &mut self,
        edit: impl FnOnce(&mut PresetBundle) -> Result<()>,
        deletion: Option<(usize, Option<usize>)>,
    ) -> Result<()> {
        let deleted = deletion.map(|(slot, _)| slot);
        let b = self.settings.bundle.as_mut().ok_or("No preset selected")?;
        let previous = b.project_config.clone();
        let edited = b.filaments.edited.clone();
        let names = b.filament_names.clone();
        let at = physical_end(b);
        let physical = mixed_dialog::materials(b).len();
        let result = (|| -> Result<()> {
            edit(b)?;
            blend_mixes(b);
            if !b.filament_names.contains(&b.filaments.selected()?.name) {
                b.filaments.select(&b.filament_names[0], true)?;
            }
            let next = b.full_config_secure()?;
            let artwork = crate::settings::artwork(&self.root, b, &next);
            let mut moves = std::collections::BTreeMap::new();
            let replacement = deletion.and_then(|(slot, target)| target.map(|to| to - usize::from(to > slot)));
            if let Some(slot) = deleted {
                let first = (0..names.len() - 1).find(|&i| !b.is_mixed_filament(i)).unwrap_or(0);
                moves.insert(slot, replacement.unwrap_or(first));
                moves.extend((slot + 1..names.len()).map(|i| (i, i - 1)));
            } else {
                let added = mixed_dialog::materials(b).len().saturating_sub(physical);
                if added > 0 {
                    moves.extend((at..names.len()).map(|i| (i, i + added)));
                }
            }
            self.editor.configure(|scene| {
                if let Some(slot) = deleted {
                    let remap = |config: &mut orca_config::DynamicConfig| {
                        if let Some(id) = config.int("extruder").filter(|&id| id > 0)
                            && let Some(&to) = moves.get(&((id - 1) as usize))
                        {
                            config.insert("extruder", Value::Int(to as i32 + 1));
                        }
                    };
                    let count = b.filament_names.len().min(MAX_SLOTS) as u8;
                    for object in &mut scene.model.objects {
                        remap(&mut object.config);
                        move_slots(object, slot, replacement);
                        for volume in &mut object.volumes {
                            remap(&mut volume.config);
                            if !volume.mmu_segmentation_facets.is_empty() && slot < MAX_SLOTS {
                                volume.mmu_segmentation_facets.set_enforcer_block_type_limit(
                                    &volume.mesh,
                                    count,
                                    (slot + 1) as u8,
                                    replacement.map_or(0, |i| i as u8 + 1),
                                );
                            }
                        }
                    }
                } else {
                    orca_presets::publish::remap_filaments(&mut scene.model, &moves);
                }
                move_tool_changes(&mut scene.model, deleted.filter(|_| replacement.is_none()), &moves);
                let count = b.filament_names.len();
                for plate in &mut scene.plates.plates {
                    match deleted {
                        Some(slot) => plate.update_first_layer_print_sequence_when_delete_filament(slot),
                        None => plate.update_first_layer_print_sequence(count),
                    }
                }
                scene.config = next;
                scene.artwork = artwork;
                scene.refresh_bed()
            })?;
            if let Some(&slot) = moves.get(&self.settings.profiles.filament) {
                self.settings.profiles.filament = slot;
            }
            Ok(())
        })();
        if result.is_err() {
            b.project_config = previous;
            b.filaments.edited = edited;
            b.filament_names = names;
        }
        result?;
        self.settings.persist(&mut self.desktop)
    }

    /// `Sidebar::change_filament`: the second filament takes the place of the first one.
    pub(super) fn merge_filament(&mut self, from: usize, to: usize) {
        let Some(b) = self.settings.bundle.as_ref() else { return };
        let parts = mixed_dialog::text(&b.project_config, "filament_mixed_components", to);
        let part = orca_config::mixer::parse_mixed_components(parts).contains(&(from as u32 + 1));
        if part && !b.is_mixed_filament(from) && b.is_mixed_filament(to) {
            self.settings.profiles.question = Some(Question::Merge(from, to));
        } else {
            self.delete_filament(from, Some(to));
        }
    }

    pub(super) fn delete_filament(&mut self, slot: usize, target: Option<usize>) {
        if let Err(e) = self.change_mix(|b| remove_slot(b, slot), Some((slot, target))) {
            self.message = e.to_string();
        }
    }

    pub fn filament_dialogs(&mut self, ctx: &Context) {
        let Some(b) = self.settings.bundle.as_ref() else { return };
        if let Some(mut mix) = self.settings.profiles.mix.take() {
            let id = Id::new("mixed filament");
            let look = crate::look::Look::new(self.dark);
            let frame = Frame::new().fill(look.panel).inner_margin(20.);
            let area = Modal::default_area(id);
            let area = if let Some(sidebar) = containers::panel::PanelState::load(ctx, Id::new("sidebar")) {
                area.anchor(Align2::LEFT_CENTER, vec2((sidebar.rect.width() - 6. - mix.width()).max(0.) / 2., 47.))
            } else {
                area
            };
            let modal = Modal::new(id).area(area).frame(frame).show(ctx, |ui| mix.show(ui, b, &self.cat));
            let closed = modal.should_close().then_some(mixed_dialog::Action::Cancel);
            let action = modal.inner.or(closed);
            match action {
                None => self.settings.profiles.mix = Some(mix),
                Some(mixed_dialog::Action::Save) => {
                    if let Err(e) = self.change_mix(|b| mix.save(b), None) {
                        self.message = e.to_string();
                    }
                }
                Some(mixed_dialog::Action::Cancel) => {}
            }
        } else if let Some(mut dialog) = self.settings.profiles.decompose.take() {
            let modal = Modal::new(Id::new("decompose color")).show(ctx, |ui| dialog.show(ui, b));
            let result = modal.inner.or(modal.should_close().then_some(false));
            match result {
                None => self.settings.profiles.decompose = Some(dialog),
                Some(true) => {
                    let first = physical_end(b);
                    let done = self.change_mix(|b| dialog.save(b), None).and_then(|()| {
                        let end = self.settings.bundle.as_ref().map_or(first, physical_end);
                        (first..end).try_for_each(|slot| self.auto_flush(&[], Some(slot), None))
                    });
                    if let Err(e) = done {
                        self.message = e.to_string();
                    }
                }
                Some(false) => {}
            }
        } else if let Some(question) = self.settings.profiles.question {
            let slots: Vec<_> = (0..b.filament_names.len()).filter(|&slot| b.is_mixed_filament(slot)).collect();
            let count = slots.len();
            let (title, label, icon, answers) = if question == Question::AllMixes {
                let label = self
                    .cat
                    .plural("Remove %1% mixed filament?", "Remove all %1% mixed filaments?", count as u32)
                    .replace("%1%", &count.to_string());
                ("Mixed Filament", label, "question", ["Yes", "No"])
            } else {
                let label = "The target mixed filament uses this physical filament as a component. \
                             Merging will remove this physical filament and may invalidate the mixed filament. Continue?";
                ("Warning", self.cat.tr(label).to_owned(), "exclamation", ["OK", "Cancel"])
            };
            use crate::release_dialogs::{confirmation_buttons, message_dialog, message_text};
            let id = "filament question";
            let width = 320.;
            let mut dialog = message_dialog(ctx, id, width);
            if let Some(sidebar) = containers::panel::PanelState::load(ctx, Id::new("sidebar")) {
                let left = (sidebar.rect.width() - width - 26.).max(0.) / 2.;
                let area = Modal::default_area(Id::new(id)).anchor(Align2::LEFT_CENTER, vec2(left, 47.));
                dialog = dialog.area(area.default_size(vec2(width, 0.)));
            }
            let logo = self.icon(icon);
            let dialog = dialog.show(ctx, |ui| {
                ui.set_width(width);
                message_text(ui, self.cat.tr(title), &label, logo);
                if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                    Some(false)
                } else {
                    confirmation_buttons(ui, self.cat.tr(answers[0]), self.cat.tr(answers[1]))
                }
            });
            if let Some(remove) = dialog.inner.or_else(|| dialog.should_close().then_some(false)) {
                self.settings.profiles.question = None;
                match question {
                    _ if !remove => {}
                    Question::Merge(from, to) => self.delete_filament(from, Some(to)),
                    Question::AllMixes => slots.into_iter().rev().for_each(|slot| self.delete_filament(slot, None)),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn height_ranges_and_supports_follow_their_filaments() {
        let mut object = orca_model::ModelObject::default();
        for (key, id) in [("support_filament", 3), ("support_interface_filament", 4)] {
            object.config.insert(key, Value::Int(id));
        }
        for (i, id) in [2, 3, 4].into_iter().enumerate() {
            let mut range = orca_config::DynamicConfig::default();
            range.insert("extruder", Value::Int(id));
            object.layer_config_ranges.insert([i as f64, i as f64 + 1.], range);
        }
        let ids = |object: &orca_model::ModelObject| {
            object.layer_config_ranges.iter().map(|(_, c)| c.int("extruder").unwrap()).collect::<Vec<_>>()
        };
        let mut merged = object.clone();
        move_slots(&mut merged, 2, Some(1));
        assert_eq!(ids(&merged), [2, 2, 3]);
        move_slots(&mut object, 2, None);
        assert_eq!(ids(&object), [2, 0, 3]);
        assert_eq!(object.config.int("support_filament"), None);
        assert_eq!(object.config.int("support_interface_filament"), Some(3));
    }
    #[test]
    fn mixed_slot_deletion_keeps_later_slots_and_their_flush_entries() -> Result<()> {
        use orca_config::{SubstitutionContext, SubstitutionRule};
        use orca_presets::Kind;
        let temp = tempfile::tempdir()?;
        let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
        let mut bundle = PresetBundle::load_vendors(temp.path(), &[], &mut context)?;
        let machine =
            bundle.printers.parse_user(Kind::Machine, br#"{"name":"Local","version":"2.5.5"}"#, &mut context)?;
        bundle.printers.presets.insert(machine.name.clone(), machine);
        bundle.printers.select("Local", true)?;
        bundle.filament_names = ["PLA", "PLA", "Mix A", "Mix B"].map(str::to_owned).into();
        let c = &mut bundle.project_config;
        c.insert("filament_is_mixed", Value::Bools(vec![0, 0, 1, 1]));
        c.insert("filament_mixed_components", Value::Strings(["", "", "1,2", "2,1"].map(str::to_owned).into()));
        c.insert("flush_multiplier", Value::Floats(vec![1.]));
        c.insert("flush_volumes_vector", Value::Floats((0..8).map(f64::from).collect()));
        c.insert("flush_volumes_matrix", Value::Floats((0..16).map(f64::from).collect()));
        remove_slot(&mut bundle, 2)?;
        let c = &bundle.project_config;
        assert_eq!(bundle.filament_names, ["PLA", "PLA", "Mix B"]);
        assert_eq!(c.bools("filament_is_mixed").unwrap(), [0, 0, 1]);
        assert_eq!(c.strings("filament_mixed_components").unwrap(), ["", "", "2,1"]);
        assert_eq!(c.floats("flush_volumes_vector").unwrap(), [0., 1., 2., 3., 6., 7.]);
        assert_eq!(c.floats("flush_volumes_matrix").unwrap(), [0., 1., 3., 4., 5., 7., 12., 13., 15.]);

        bundle.filament_names.insert(2, "PLA".into());
        let c = &mut bundle.project_config;
        c.insert("filament_is_mixed", Value::Bools(vec![0, 0, 0, 1]));
        c.insert("filament_mixed_components", Value::Strings(["", "", "", "3,2"].map(str::to_owned).into()));
        c.insert("filament_mixed_sublayer_ratios", Value::Strings(["", "", "", "0.5,0.5"].map(str::to_owned).into()));
        let colors = ["#111111", "#FF0000", "#0000FF", "#00FF00"];
        c.insert("filament_colour", Value::Strings(colors.map(str::to_owned).into()));
        remove_slot(&mut bundle, 0)?;
        blend_mixes(&mut bundle);
        let c = &bundle.project_config;
        assert_eq!(c.strings("filament_mixed_components").unwrap(), ["", "", "2,1"], "a physical filament goes too");
        let blend = orca_config::mixer::blend_color_multi(&["#0000FF".into(), "#FF0000".into()], &[50, 50]);
        assert_eq!(c.strings("filament_colour").unwrap(), ["#FF0000", "#0000FF", &blend]);
        remove_slot(&mut bundle, 0)?;
        assert!(remove_slot(&mut bundle, 0).is_err(), "the last physical filament stays");
        Ok(())
    }

    #[test]
    fn tool_changes_follow_their_filament() {
        let changes = |model: &orca_model::Model| -> Vec<(Type, u32)> {
            model.plates_custom_gcodes[&0].gcodes.iter().map(|i| (i.kind, i.extruder)).collect()
        };
        let mut model = orca_model::Model::default();
        let item = |kind, extruder| Item { print_z: 1., kind, extruder, color: String::new(), extra: String::new() };
        let list = vec![item(Type::ToolChange, 3), item(Type::PausePrint, 3), item(Type::ToolChange, 4)];
        model.plates_custom_gcodes.entry(0).or_default().gcodes = list.clone();
        move_tool_changes(&mut model, Some(2), &[(2, 0), (3, 2)].into());
        assert_eq!(changes(&model), [(Type::PausePrint, 3), (Type::ToolChange, 3)]);
        model.plates_custom_gcodes.entry(0).or_default().gcodes = list;
        move_tool_changes(&mut model, None, &[(2, 3), (3, 4)].into());
        assert_eq!(changes(&model), [(Type::ToolChange, 4), (Type::PausePrint, 3), (Type::ToolChange, 5)]);
    }

    #[test]
    fn recalculation_obeys_support_and_preserves_mixed() {
        let mut c = orca_config::DynamicConfig::full_print_config();
        c.insert("filament_is_support", Value::Bools(vec![0, 1, 0]));
        c.insert("filament_is_mixed", Value::Bools(vec![0, 0, 1]));
        let mut m = [0., 1., 2., 3., 0., 4., 5., 6., 0.];
        let original = m;
        recalculate(std::path::Path::new("."), &c, &["#ffffff".into(), "#000000".into(), "#223344".into()], &mut m);
        assert_eq!(m[1], f64::from(orca_config::flush::FLUSH_VOLUME_TO_SUPPORT));
        assert!(m[3] >= f64::from(orca_config::flush::MIN_FLUSH_VOLUME_FROM_SUPPORT));
        for i in [0, 2, 4, 5, 6, 7, 8] {
            assert_eq!(m[i], original[i]);
        }
    }
    #[test]
    fn flushing_volumes_follow_the_colours() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut app = crate::preset_dialogs::tests::test_app(temp.path())?;
        app.change_filaments(true);
        app.change_filaments(true);
        let matrix = |app: &App| app.editor.scene.config.floats("flush_volumes_matrix").unwrap().to_vec();
        let colours = |app: &App| app.editor.scene.config.strings("filament_colour").unwrap().to_vec();
        assert_eq!(colours(&app)[1..], COLOURS[..2]);
        assert_eq!(colours(&app)[1..], app.editor.scene.config.strings("filament_multi_colour").unwrap()[1..]);
        let n = colours(&app).len();
        let expected = |app: &App| {
            let mut m = vec![0.; n * n];
            recalculate(&app.root, &app.editor.scene.config, &colours(app), &mut m);
            m
        };
        assert_eq!(matrix(&app), expected(&app));
        // A new colour replaces its row and column and leaves what was typed for others.
        let b = app.settings.bundle.as_mut().unwrap();
        let mut own = b.project_config.floats("flush_volumes_matrix").unwrap().to_vec();
        own[1] = 777.;
        own[2] = 888.;
        b.project_config.insert("flush_volumes_matrix", Value::Floats(own));
        let mut new = colours(&app);
        new[2] = "#000000".into();
        app.settings.bundle.as_mut().unwrap().project_config.insert("filament_colour", Value::Strings(new));
        app.refresh_profiles()?;
        app.desktop.config.settings["app"]["auto_calculate_flush"] = "disabled".into();
        app.auto_flush(&["all", "color change"], Some(2), None)?;
        assert_eq!(matrix(&app)[1..3], [777., 888.]);
        app.desktop.config.settings["app"]["auto_calculate_flush"] = "color change".into();
        app.auto_flush(&["all"], Some(2), None)?;
        assert_eq!(matrix(&app)[1..3], [777., 888.]);
        app.auto_flush(&["all", "color change"], Some(2), None)?;
        let mut wanted = expected(&app);
        wanted[1] = 777.;
        assert_eq!(matrix(&app), wanted);
        Ok(())
    }
}
