//! The filament browser of the guide (resources/web/guide/22/common.js).
use super::Catalogue;
use std::collections::BTreeSet;

const TYPES: &[&str] = &["pla", "abs", "pet", "tpu", "pc"];
const VENDORS: &[&str] = &["generic"];

/// One column of check boxes that narrow the list.
#[derive(Default)]
pub struct Column {
    pub search: String,
    pub rows: Vec<Row>,
}
pub struct Row {
    pub label: String,
    /// The printers `[model++nozzle]` that this row stands for, in the first column.
    pub models: Vec<String>,
    pub on: bool,
}
impl Column {
    /// Rows by lower-case name, the usual ones first.
    fn sorted(rows: Vec<String>, first: &[&str]) -> Self {
        let mut seen = BTreeSet::new();
        let mut rows: Vec<_> = rows.into_iter().filter(|r| seen.insert(r.to_lowercase())).collect();
        rows.sort_by_key(|r| first.iter().position(|f| *f == r.to_lowercase()).unwrap_or(first.len()));
        Self::new(rows.into_iter().map(|label| (label, vec![])))
    }
    fn new(rows: impl Iterator<Item = (String, Vec<String>)>) -> Self {
        let rows = rows.map(|(label, models)| Row { label, models, on: true }).collect();
        Self { search: String::new(), rows }
    }
    pub fn all(&self) -> bool {
        self.rows.iter().all(|r| r.on)
    }
    pub fn found(&self, label: &str) -> bool {
        label.to_lowercase().contains(&self.search.trim().to_lowercase())
    }
    fn on(&self, label: &str) -> bool {
        self.rows.iter().any(|r| r.on && r.label == label)
    }
}
/// The presets of one filament for several printers.
#[derive(Debug, PartialEq)]
pub struct Item {
    pub name: String,
    vendor: String,
    material: String,
    presets: Vec<String>,
    models: String,
    pub on: bool,
    /// Removed by the text filter.
    hidden: bool,
}
#[derive(Default)]
pub struct Browser {
    pub printers: Column,
    pub types: Column,
    pub vendors: Column,
    pub filter: String,
    pub items: Vec<Item>,
    /// The usual filaments of the chosen printers.
    usual: BTreeSet<String>,
    /// The first three columns have no effect before one of them was used.
    pub narrowed: bool,
}
fn short(name: &str) -> &str {
    name.split('@').next().unwrap_or_default().trim()
}
impl Browser {
    /// `SortUI`
    pub(super) fn new(c: &Catalogue) -> Self {
        let models: Vec<_> = c.models.iter().filter(|m| !m.selected.is_empty()).collect();
        let nozzles: Vec<String> =
            models.iter().flat_map(|m| m.selected.iter().map(|n| format!("{}++{n}", m.id))).collect();
        let generic = |v: &str| v.to_lowercase() == "generic";
        let list = c.filaments.iter().filter(|(_, f)| generic(&f.vendor));
        let list = list.chain(c.filaments.iter().filter(|(_, f)| !generic(&f.vendor)));
        let mut items: Vec<Item> = vec![];
        for (name, f) in list {
            // Names are searched without brackets, as in the original.
            if !f.models.is_empty() && !nozzles.iter().any(|n| f.models.contains(n.as_str())) {
                continue;
            }
            let same = |i: &&mut Item| i.vendor == f.vendor && i.material == f.material && i.name == short(name);
            if let Some(item) = items.iter_mut().find(same) {
                if item.models.is_empty() || f.models.is_empty() {
                    item.models.clear();
                } else {
                    item.models += &f.models;
                }
                item.presets.push(name.trim().to_owned());
                item.on |= f.selected;
            } else {
                items.push(Item {
                    name: short(name).to_owned(),
                    vendor: f.vendor.clone(),
                    material: f.material.clone(),
                    presets: vec![name.trim().to_owned()],
                    models: f.models.clone(),
                    on: f.selected,
                    hidden: false,
                });
            }
        }
        let rows =
            models.iter().map(|m| (m.id.clone(), m.selected.iter().map(|n| format!("[{}++{n}]", m.id)).collect()));
        let mut b = Self {
            printers: Column::new(rows),
            types: Column::sorted(items.iter().map(|i| i.material.clone()).collect(), TYPES),
            vendors: Column::sorted(items.iter().map(|i| i.vendor.clone()).collect(), VENDORS),
            filter: String::new(),
            items,
            narrowed: false,
            usual: models.iter().flat_map(|m| m.materials.iter().cloned()).collect(),
        };
        if !b.items.iter().any(|i| i.on) {
            b.choose_usual();
        }
        b
    }
    /// `ChooseDefaultFilament`. Only names without a printer are compared, up to the first `@`.
    pub fn choose_usual(&mut self) {
        for item in &mut self.items {
            let all: String = item.presets.iter().map(|p| format!("{p};")).collect();
            item.on = short(&all).split(';').any(|name| !name.is_empty() && self.usual.contains(name));
        }
    }
    /// `SortFilament`
    pub fn visible(&self, item: &Item) -> bool {
        let mut models = self.printers.rows.iter().filter(|r| r.on).flat_map(|r| &r.models);
        if item.hidden || !self.narrowed {
            return !item.hidden;
        }
        self.types.on(&item.material)
            && self.vendors.on(&item.vendor)
            && (item.models.is_empty() || models.any(|m| item.models.contains(m.as_str())))
    }
    /// Applies the text filter to the items as they are now.
    pub fn refilter(&mut self) {
        let text = self.filter.trim().to_lowercase();
        for item in &mut self.items {
            item.hidden = match &*text {
                "::checked" => !item.on,
                "::unchecked" => item.on,
                _ => !item.name.to_lowercase().contains(&text),
            };
        }
    }
    pub fn check_visible(&mut self, on: bool) {
        let shown: Vec<bool> = self.items.iter().map(|i| self.visible(i)).collect();
        for (item, _) in self.items.iter_mut().zip(shown).filter(|(_, shown)| *shown) {
            item.on = on;
        }
    }
    /// `UpdateStats`
    pub fn count(&self) -> String {
        let shown = self.items.iter().filter(|i| self.visible(i)).count();
        let all = self.items.len();
        let text = format!("{} / {all}", self.items.iter().filter(|i| i.on).count());
        if all > shown { format!("{text} [{shown}]") } else { text }
    }
    pub fn chosen(&self) -> BTreeSet<String> {
        self.items.iter().filter(|i| i.on).flat_map(|i| i.presets.iter().cloned()).collect()
    }
}
