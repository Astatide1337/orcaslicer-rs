//! TextureImportDialog stages colors and their recipes until Confirm. Dialog IDs
//! are one based. Only the project numbers put physical slots before mixtures.
use super::{App, Paint, filaments, texture_import};
use crate::controls::{ComboBox, Tip};
use crate::{
    colour::decompose,
    mixed_dialog::{self, Mixed},
};
use eframe::egui::{Color32, ScrollArea, Ui};
use orca_presets::PresetBundle;

#[derive(Clone, PartialEq, Debug)]
struct Formula {
    ids: Vec<usize>,
    ratios: Vec<i32>,
}
#[derive(Clone)]
struct Extra {
    color: String,
    mix: Option<Formula>,
}

#[derive(Clone, Default)]
pub(super) struct Mapping {
    pub slots: Vec<usize>,
    original: usize,
    added: Vec<Extra>,
    pub dropped: bool,
}

impl Mapping {
    pub fn colors(&self) -> impl Iterator<Item = &String> {
        self.added.iter().map(|e| &e.color)
    }
    pub fn physical(&self) -> usize {
        self.added.iter().take_while(|e| e.mix.is_none()).count()
    }
    pub fn number(&self, slot: usize, original: usize, at: usize) -> usize {
        if slot <= at || slot > original + self.physical() {
            slot
        } else if slot > original {
            at + slot - original
        } else {
            slot + self.physical()
        }
    }
    fn add(&mut self, original: usize, color: String, mix: Option<Formula>) -> Option<usize> {
        if original + self.added.len() >= 32 {
            self.dropped = true;
            return None;
        }
        self.added.push(Extra { color, mix });
        Some(original + self.added.len())
    }
    fn ingredient(
        &mut self,
        original: usize,
        materials: &[mixed_dialog::Material<'_>],
        color: String,
    ) -> Option<usize> {
        if let Some(m) = materials.iter().find(|m| {
            m.color.eq_ignore_ascii_case(&color)
                && (matches!(m.kind, "PLA" | "PLA Basic") || m.name.contains("PLA Basic"))
        }) {
            return Some(m.id as usize);
        }
        self.physical_color(original, color)
    }
    fn physical_color(&mut self, original: usize, color: String) -> Option<usize> {
        if let Some(i) = self.added.iter().position(|e| e.mix.is_none() && e.color.eq_ignore_ascii_case(&color)) {
            return Some(original + i + 1);
        }
        self.add(original, color, None)
    }
    fn recipe(
        &mut self,
        original: usize,
        materials: &[mixed_dialog::Material<'_>],
        installed: &[(usize, Formula)],
        recipe: decompose::Recipe,
    ) -> Option<usize> {
        let mut formula = Formula { ids: vec![], ratios: vec![] };
        for c in recipe.components {
            formula.ids.push(self.ingredient(original, materials, c.color)?);
            formula.ratios.push(c.ratio);
        }
        if let Some((slot, _)) = installed.iter().find(|(_, m)| *m == formula) {
            return Some(*slot);
        }
        if let Some(i) = self.added.iter().position(|e| e.mix.as_ref() == Some(&formula)) {
            return Some(original + i + 1);
        }
        self.add(original, recipe.color, Some(formula))
    }
    // Manual decomposition always creates a new mixture. A standard base
    // can reuse an official Basic filament, or one staged by this dialog.
    fn manual(&self, row: usize, materials: &[mixed_dialog::Material<'_>], recipe: &decompose::Recipe) -> Option<Self> {
        if recipe.components.len() < 2 {
            return None;
        }
        let mut next = self.clone();
        let mut mix = Formula { ids: vec![], ratios: vec![] };
        for c in &recipe.components {
            let id = if c.slot != 0 {
                materials.iter().find(|m| m.id == c.slot)?.id as usize
            } else if let Some(m) = materials.iter().find(|m| {
                (m.name.contains("Bambu PLA Basic") || m.name.contains("Bambu PETG Basic"))
                    && m.color.eq_ignore_ascii_case(&c.color)
            }) {
                m.id as usize
            } else {
                next.physical_color(self.original, c.color.clone())?
            };
            mix.ids.push(id);
            mix.ratios.push(c.ratio);
        }
        next.slots[row] = next.add(self.original, recipe.color.clone(), Some(mix))?;
        next.reorder(self.original, |_| true);
        Some(next)
    }

    // Keep a base even if its only use is inside a selected recipe.
    fn compact(&mut self, original: usize) {
        let mut keep = self.slots.clone();
        for (i, e) in self.added.iter().enumerate() {
            if let Some(m) = &e.mix
                && self.slots.contains(&(original + i + 1))
            {
                keep.extend_from_slice(&m.ids);
            }
        }
        self.reorder(original, |slot| keep.contains(&slot));
    }

    fn reorder(&mut self, original: usize, keep: impl Fn(usize) -> bool) {
        let mut ids: Vec<_> = (0..=original + self.added.len()).collect();
        let mut retained: Vec<_> = self.added.drain(..).enumerate().filter(|(i, _)| keep(original + i + 1)).collect();
        retained.sort_by_key(|(_, e)| e.mix.is_some());

        for (new, (old, _)) in retained.iter().enumerate() {
            ids[original + old + 1] = original + new + 1;
        }
        for slot in &mut self.slots {
            *slot = ids[*slot]
        }
        for (_, mut e) in retained {
            if let Some(m) = &mut e.mix {
                for id in &mut m.ids {
                    *id = ids[*id]
                }
            }
            self.added.push(e);
        }
    }
    pub fn retain_physical(mut self, retained: &mut texture_import::Retained) {
        let end = self.original + self.physical();
        for slot in &mut self.slots {
            if *slot > end {
                *slot = 0;
            }
        }
        self.compact(self.original);
        retained.remember(&self.slots, self.colors().cloned().collect(), self.original);
    }

    // The setup wizard can supply the first physical slot after Confirm.
    pub fn prepare_confirm(&mut self, count: usize) -> Result<(), String> {
        self.compact(self.original);
        if self.original == count {
            return Ok(());
        }
        if self.original != 0 || count + self.added.len() > 32 {
            return Err("The material list changed during import.".into());
        }
        for slot in &mut self.slots {
            *slot += count;
        }
        for e in &mut self.added {
            if let Some(m) = &mut e.mix {
                for id in &mut m.ids {
                    *id += count;
                }
            }
        }
        self.original = count;
        Ok(())
    }

    pub fn install(&self, b: &mut PresetBundle) -> Result<(), String> {
        let original = b.filament_names.len();
        let at = filaments::physical_end(b);
        let preset = basic_preset(b);
        for e in &self.added {
            if let Some(m) = &e.mix {
                let ids = m.ids.iter().map(|&id| self.number(id, original, at) as u32).collect();
                Mixed::from_components(ids, m.ratios.clone()).save(b).map_err(|e| e.to_string())?;
            } else {
                filaments::insert_physical(b, e.color.clone(), preset.as_deref()).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
}

fn basic_preset(b: &PresetBundle) -> Option<String> {
    let printer = b.printers.selected().ok()?;
    let basic = |name: &str| name == "Bambu PLA Basic" || name.starts_with("Bambu PLA Basic @");
    if let Some(name) = printer
        .config
        .strings("default_filament_profile")
        .unwrap_or_default()
        .iter()
        .find(|s| basic(s) && b.filaments.find(s).is_some())
    {
        return Some(name.clone());
    }
    b.filaments
        .presets
        .values()
        .filter(|p| basic(&p.name) && p.compatible_with(printer))
        .min_by_key(|p| p.vendor.is_none())
        .map(|p| p.name.clone())
        .or_else(|| b.filaments.selected().ok().map(|p| p.name.clone()))
}

impl Paint {
    pub(super) fn mapping(&self, existing: &[String]) -> Mapping {
        if let Some(m) = &self.mixed {
            return m.clone();
        }
        let (slots, colors, dropped) = texture_import::resolve(&self.colors, &self.slots, existing, &self.retained);
        Mapping {
            slots,
            original: existing.len(),
            added: colors.into_iter().map(|color| Extra { color, mix: None }).collect(),
            dropped,
        }
    }
    pub(super) fn auto_mix(&mut self, app: &App, existing: &[String]) {
        let Ok(json) = std::fs::read_to_string(app.root.join("filament_mixing/standard_color_recipes.json")) else {
            return;
        };
        let entries = decompose::standards(&json);
        let b = app.settings.bundle.as_ref();
        let materials = b.map(mixed_dialog::materials).unwrap_or_default();
        let mut installed = vec![];
        if let Some(b) = b {
            for i in 0..existing.len() {
                if b.is_mixed_filament(i) {
                    let m = Mixed::new(Some(i), b);
                    installed.push((
                        i + 1,
                        Formula { ids: m.components.into_iter().map(|v| v as usize).collect(), ratios: m.ratios },
                    ));
                }
            }
        }
        let mut mapping = self.mapping(existing);
        mapping.dropped = false;
        let mut changed = false;
        for &i in &self.rows {
            if let Some(recipe) = decompose::standard(&entries, self.colors[i], self.mix_mode, "PLA Basic")
                && let Some(slot) = mapping.recipe(existing.len(), &materials, &installed, recipe)
            {
                mapping.slots[i] = slot;
                changed = true;
            }
        }
        if changed {
            mapping.compact(existing.len());
            self.mixed = Some(mapping);
            self.auto_mixed = true;
        }
    }
    pub(super) fn pick(&mut self, row: usize, slot: usize, original: usize) {
        if let Some(m) = &mut self.mixed {
            let [r, g, b] = self.colors[row];
            if slot != 0 {
                m.slots[row] = slot
            } else if let Some(id) = m.physical_color(original, format!("#{r:02X}{g:02X}{b:02X}")) {
                m.slots[row] = id;
                // Keep unassigned recipes available for subsequent row changes.
                m.reorder(original, |_| true);
            }
        } else {
            self.slots[row] = slot
        }
    }
}

impl App {
    pub(super) fn decompose_row(&self, ctx: &eframe::egui::Context, paint: &mut Paint) {
        use eframe::egui::{Id, Modal};
        let Some((row, mut dialog)) = paint.decompose.take() else { return };
        let Some(b) = self.settings.bundle.as_ref() else { return };
        let materials = mixed_dialog::materials(b);
        let mapping = paint.mapping(&self.import_filaments());
        let stage = |recipe: &decompose::Recipe| mapping.manual(row, &materials, recipe);
        let modal = Modal::new(Id::new("texture decompose"))
            .show(ctx, |ui| dialog.controls(ui, b, Some(&|r| stage(r).is_some())));
        if modal.should_close() {
            return;
        }
        match modal.inner {
            Some(true) => {
                if let Some(next) = dialog.selected_recipe().and_then(stage) {
                    paint.mixed = Some(next)
                }
            }
            Some(false) => (),
            None => paint.decompose = Some((row, dialog)),
        }
    }

    pub(super) fn mapping_controls(&self, ui: &mut Ui, paint: &mut Paint, existing: &[String]) {
        ui.label(self.tr("Filament Mapping"));
        if crate::controls::tick(ui, &mut paint.auto_merge, self.tr("Auto-merge same filament")).changed() {
            paint.rematch(existing, false);
        }
        ui.horizontal(|ui| {
            let modes = [("CMYW", self.tr("One-click CMYW auto-mix")), ("RYBW", self.tr("One-click RYBW auto-mix"))];
            let label = &modes[usize::from(paint.mix_mode == "RYBW")].1;
            ui.menu_button(label, |ui| {
                for (mode, name) in &modes {
                    if ui.selectable_label(paint.mix_mode == *mode, name).clicked() {
                        paint.mix_mode = mode;
                        paint.auto_mix(self, existing);
                        ui.close();
                    }
                }
            })
            .response
            .tip(self.tr("Choose the one-click auto-mix mode for texture color import"));
            if paint.auto_mixed
                && ui
                    .button(self.tr("Reset"))
                    .tip(self.tr("Reset filament mapping to the state before one-click mixing"))
                    .clicked()
            {
                paint.rematch(existing, false);
            }
        });
        let mapping = paint.mapping(existing);
        let installed = existing.len();
        let at = self.settings.bundle.as_ref().map_or(installed, filaments::physical_end);
        let available = existing.iter().chain(mapping.colors()).collect::<Vec<_>>();
        let limit = if paint.mixed.is_some() { available.len() } else { installed };
        let mut choices: Vec<_> = (0..=limit.min(32)).collect();
        choices.sort_by_key(|&i| mapping.number(i, installed, at));
        if mapping.dropped {
            ui.colored_label(
                Color32::from_rgb(255, 111, 0),
                self.tr("The project supports up to %d filaments. Extra filaments will be discarded.")
                    .replace("%d", "32"),
            );
        }
        ScrollArea::vertical().max_height(300.).show(ui, |ui| {
            for i in paint.rows.clone() {
                let [r, g, b] = paint.colors[i];
                let mut slot = mapping.slots[i];
                ui.horizontal(|ui| {
                    ui.colored_label(Color32::from_rgb(r, g, b), "■");
                    ui.monospace(format!("#{r:02X}{g:02X}{b:02X}"));
                    let label = |i: usize| {
                        if i == 0 {
                            self.tr("Add filament")
                        } else {
                            format!(
                                "{}  {}",
                                mapping.number(i, installed, at),
                                available.get(i - 1).map_or("", |s| s.as_str())
                            )
                        }
                    };
                    ComboBox::from_id_salt(i).selected_text(label(slot)).show_ui(ui, |ui| {
                        if let Some(b) = &self.settings.bundle
                            && at > 0
                            && ui.button(self.tr("Decompose Color")).clicked()
                        {
                            let dialog = crate::colour::decompose_dialog::Decompose::for_target(
                                None,
                                paint.colors[i],
                                b,
                                &self.root,
                            );
                            paint.decompose = Some((i, Box::new(dialog)));
                            ui.close();
                        }
                        for &i in &choices {
                            crate::controls::row_value(ui, &mut slot, i, label(i));
                        }
                    });
                });
                if slot != mapping.slots[i] {
                    paint.pick(i, slot, installed)
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe(ratios: [i32; 2]) -> decompose::Recipe {
        let components = ["#0086D6", "#EC008C"]
            .into_iter()
            .zip(ratios)
            .map(|(color, ratio)| decompose::Component { slot: 0, color: color.into(), ratio, base: String::new() })
            .collect();
        decompose::Recipe { color: "#965E9E".into(), components }
    }

    #[test]
    fn equal_color_does_not_override_ingredient_order_or_ratio() {
        let mut m = Mapping::default();
        let installed = [(3, Formula { ids: vec![2, 1], ratios: vec![20, 80] })];
        let materials = [(1, "#0086d6"), (2, "#EC008C")].map(|(id, color)| mixed_dialog::Material {
            id,
            color,
            name: "",
            kind: "PLA",
        });
        for (ratios, expected) in [([20, 80], 4), ([80, 20], 5), ([20, 80], 4)] {
            assert_eq!(m.recipe(3, &materials, &installed, recipe(ratios)), Some(expected));
        }
    }

    #[test]
    fn cap_counts_uncompacted_colors_and_every_ingredient() {
        let mut m = Mapping::default();
        assert_eq!(m.recipe(30, &[], &[], recipe([20, 80])), None);
        assert!(m.dropped);
        m.compact(30);
        assert_eq!(m.colors().count(), 0);
        assert_eq!(m.recipe(29, &[], &[], recipe([20, 80])), Some(32));
    }

    #[test]
    fn wizard_and_compaction_renumber_both_rows_and_ingredients() {
        let mut m = Mapping::default();
        m.physical_color(0, "#123456".into());
        let id = m.recipe(0, &[], &[], recipe([20, 80])).unwrap();
        let tail = m.physical_color(0, "#ABCDEF".into()).unwrap();
        m.slots = vec![id, tail];
        m.compact(0);
        assert_eq!(m.slots, [4, 3]);
        assert!(m.prepare_confirm(29).is_err());
        m.prepare_confirm(1).unwrap();
        assert_eq!(m.slots, [5, 4]);
        assert_eq!(m.added[3].mix.as_ref().unwrap().ids, [2, 3]);
    }

    #[test]
    fn material_list_reuses_explicit_slots_in_recipe_order() {
        let materials =
            [1, 3].map(|id| mixed_dialog::Material { id, name: "Generic PLA", color: "#FFFFFF", kind: "PLA" });
        let m = Mapping { original: 3, slots: vec![1], ..Default::default() };
        let mut recipe = recipe([20, 80]);
        recipe.components[0].slot = 3;
        recipe.components[1].slot = 1;
        let next = m.manual(0, &materials, &recipe).unwrap();
        assert_eq!(next.slots, [4]);
        assert_eq!(next.added[0].mix.as_ref().unwrap().ids, [3, 1]);
        recipe.components[1].slot = 2;
        assert!(m.manual(0, &materials, &recipe).is_none());
        recipe.components.pop();
        assert!(m.manual(0, &materials, &recipe).is_none());
    }

    #[test]
    fn manual_recipe_reuses_only_official_bases_and_counts_staged_slots() {
        let materials = [(1, "Generic PLA", "#0086D6"), (2, "Bambu PLA Basic @BBL A1", "#EC008C")]
            .map(|(id, name, color)| mixed_dialog::Material { id, name, color, kind: "PLA" });
        let mut m = Mapping { original: 2, slots: vec![1, 2], ..Default::default() };
        let recipe = recipe([20, 80]);
        let first = m.manual(0, &materials, &recipe).unwrap();
        assert_eq!(first.added[1].mix.as_ref().unwrap().ids, [3, 2]);
        let second = first.manual(1, &materials, &recipe).unwrap();
        assert_eq!(second.slots, [4, 5]);
        assert_eq!(second.physical(), 1);
        m.original = 30;
        let full = m.manual(0, &materials, &recipe).unwrap();
        assert!(full.manual(1, &materials, &recipe).is_none());
        assert_eq!(full.slots, [32, 2]);
    }
}
