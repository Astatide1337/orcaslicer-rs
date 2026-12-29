//! The settings that can be published and the author's selection (PublishSettingsDialog.cpp).
use orca_config::{
    ConfigOption, DynamicConfig, Value,
    defs::OptionDef,
    enums::{ConfigEnum, ExtruderType as Drive, NozzleVolumeType as Volume},
    keys::{FILAMENT_OPTIONS_WITH_VARIANT, PRINT_OPTIONS_WITH_VARIANT},
    mixer::{parse_mixed_components, parse_mixed_ratios},
    variants::{Columns, MACHINE, PROCESS, get_nozzle_volume_type_string},
};
use orca_i18n::Language;
use orca_model::{Model, custom_gcode::Type};
use orca_presets::{Kind, PresetBundle, publish};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Printer,
    Filament,
    Process,
}
impl Area {
    pub const ALL: [Self; 3] = [Self::Printer, Self::Filament, Self::Process];
    pub fn title(self) -> &'static str {
        match self {
            Self::Printer => "Printer",
            Self::Filament => "Filament",
            Self::Process => "Process",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Setting,
    Color,
    Type,
}
#[derive(Clone, Debug)]
pub struct Row {
    pub key: String,
    pub group: String,
    pub label: String,
    pub value: String,
    pub unit: String,
    pub need: Need,
    pub checked: bool,
    /// Changed since the preset was saved.
    pub dirty: bool,
    pub shown: bool,
}
#[derive(Clone, Debug)]
pub struct Page {
    pub area: Area,
    pub title: String,
    /// The filament slot, from 0.
    pub slot: usize,
    pub mixed: bool,
    pub enabled: bool,
    pub full: bool,
    pub rows: Vec<Row>,
}
impl Page {
    fn new(area: Area, title: String, slot: usize) -> Self {
        Self { area, title, slot, mixed: false, enabled: false, full: false, rows: vec![] }
    }
    /// Filaments show their settings after "Enable".
    pub fn open(&self) -> bool {
        self.area != Area::Filament || self.enabled
    }
    pub fn selected(&self) -> bool {
        if self.area == Area::Filament { self.enabled } else { self.rows.iter().any(|r| r.checked) }
    }
    fn check(&mut self, test: impl Fn(&Row) -> bool) {
        if let Some(row) = self.rows.iter_mut().find(|r| test(r)) {
            row.checked = true;
        }
    }
}
/// What was published last, or came with an opened file.
#[derive(Clone, Default)]
pub struct Selection {
    pub keys: Vec<String>,
    pub materials: Vec<publish::Material>,
    /// The file has no process layout: `key#0` stands for every extruder.
    pub legacy: bool,
}
/// A mixed filament whose component is not published well enough.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Missing {
    pub mix: usize,
    pub component: usize,
    /// The component is enabled, but its material is not required.
    pub enabled: bool,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter<'a> {
    Text(&'a str),
    Checked(bool),
}

pub struct Choices {
    pub pages: Vec<Page>,
    components: BTreeMap<usize, Vec<usize>>,
}

fn element<'a>(c: &'a DynamicConfig, key: &str, slot: usize) -> &'a str {
    c.strings(key).and_then(|v| v.get(slot)).map_or("", String::as_str)
}
pub fn color(c: &DynamicConfig, slot: usize) -> &str {
    element(c, "filament_colour", slot)
}
fn flag(c: &DynamicConfig, key: &str, slot: usize) -> bool {
    c.bools(key).and_then(|v| v.get(slot)).is_some_and(|b| *b != 0)
}
/// The components of a mixed filament, from 1.
pub fn components(c: &DynamicConfig, slot: usize) -> Vec<u32> {
    parse_mixed_components(element(c, "filament_mixed_components", slot))
}
pub fn is_gradient(c: &DynamicConfig, slot: usize) -> bool {
    flag(c, "filament_mixed_gradient", slot)
}
pub fn ratios(c: &DynamicConfig, slot: usize, n: usize) -> Vec<f64> {
    let parsed = parse_mixed_ratios(element(c, "filament_mixed_sublayer_ratios", slot), n);
    if parsed.len() == n { parsed } else { vec![1. / n as f64; n] }
}
/// `mixed_filament_label`: "1 (60%) + 2 (40%)", or "1 → 2" for a gradient.
fn mixed_label(c: &DynamicConfig, slot: usize, cat: &Language) -> String {
    let ids = components(c, slot);
    if ids.is_empty() {
        return cat.tr("Mixed filament").into();
    }
    if is_gradient(c, slot) {
        return ids.iter().map(u32::to_string).collect::<Vec<_>>().join(" → ");
    }
    let share = ratios(c, slot, ids.len());
    let parts: Vec<_> = ids.iter().zip(share).map(|(id, r)| format!("{id} ({}%)", (r * 100. + 0.5) as i32)).collect();
    parts.join(" + ")
}

/// `project_used_filament_slots`: slots that any plate uses, from 0. The components of a mixed
/// filament count too.
pub fn used_slots(c: &DynamicConfig, model: &Model) -> BTreeSet<usize> {
    let mut used = BTreeSet::new();
    let mut add = |id: i32| {
        if id > 0 {
            used.insert(id as u32 - 1);
        }
    };
    let global = |key: &str| c.int(key).unwrap_or(0);
    for object in &model.objects {
        let own = |key: &str| object.config.int(key).unwrap_or(0);
        for id in object.volumes.iter().flat_map(|v| v.get_extruders(&object.config)) {
            add(id);
        }
        for (_, range) in object.layer_config_ranges.iter() {
            add(range.int("extruder").unwrap_or(0));
        }
        let support = match (object.config.bool("enable_support"), object.config.int("raft_layers")) {
            (Some(on), _) => on,
            (None, Some(layers)) => layers > 0,
            _ => c.bool("enable_support") == Some(true) || global("raft_layers") > 0,
        };
        let mut first = |keys: &[&str], fallback: &str| {
            add(keys.iter().map(|k| own(k)).find(|id| *id != 0).unwrap_or_else(|| global(fallback)));
        };
        if support {
            for key in ["support_interface_filament", "support_filament"] {
                first(&[key], key);
            }
        }
        let [outer, inner] = ["outer_wall_filament_id", "inner_wall_filament_id"];
        first(&[outer, inner], outer);
        first(&[inner, outer], inner);
        for key in ["sparse_infill_filament_id", "internal_solid_filament_id"] {
            first(&[key], key);
        }
        for key in ["top_surface_filament_id", "bottom_surface_filament_id"] {
            first(&[key, "internal_solid_filament_id"], key);
        }
    }
    // Plates keep their tool changes without a model as well, but nothing prints then.
    if !model.objects.is_empty() {
        for item in model.plates_custom_gcodes.values().flat_map(|info| &info.gcodes) {
            if item.kind == Type::ToolChange {
                add(item.extruder as i32);
            }
        }
    }
    let ids: Vec<_> = used.iter().map(|slot| *slot as i32 + 1).collect();
    let mut out: BTreeSet<_> = c.expand_mixed_filament_ids(&ids).into_iter().map(|id| id as usize - 1).collect();
    out.extend(used.iter().map(|slot| *slot as usize).filter(|slot| flag(c, "filament_is_mixed", *slot)));
    out
}

/// `double_to_string`: at most four decimals.
fn decimal(v: f64) -> String {
    let text = format!("{v:.4}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.into()
}
/// A number as a C++ stream writes it, with six significant digits.
fn stream(v: f64) -> String {
    format!("{v:.5e}").parse::<f64>().map_or_else(|_| v.to_string(), |v| v.to_string())
}
const PATTERNS: [&str; 8] = [
    "top_surface_pattern",
    "bottom_surface_pattern",
    "internal_solid_infill_pattern",
    "sparse_infill_pattern",
    "ironing_pattern",
    "support_ironing_pattern",
    "support_pattern",
    "support_interface_pattern",
];
/// `get_string_value`. Without an index a list shows its first element, except where the
/// settings tab shows the whole list.
pub fn value_text(def: &OptionDef, option: Option<&ConfigOption>, index: Option<usize>, cat: &Language) -> String {
    let i = index.unwrap_or(0);
    let Some(option) = option.filter(|o| !(o.is_vector() && i < o.len().unwrap_or(0) && o.is_nil_at(i))) else {
        return cat.tr("N/A").into();
    };
    let choice = |v: i32| {
        // Patterns offer a part of the list, so the value is not the position of its label.
        let at = if PATTERNS.contains(&def.key) {
            let name = def.enum_map.and_then(|m| m.entries.iter().find(|e| e.1 == v)).map(|e| e.0);
            name.and_then(|name| def.enum_values.iter().position(|x| *x == name))
        } else {
            usize::try_from(v).ok()
        };
        at.and_then(|at| def.enum_labels.get(at)).map(|label| cat.tr(label).to_owned())
    };
    let joined = |v: &[i32]| v.iter().map(i32::to_string).collect::<Vec<_>>().join(",");
    match &option.value {
        Value::Float(v) => Some(decimal(*v)),
        Value::Floats(v) => v.get(i).map(|v| decimal(*v)),
        Value::Percent(v) => Some(format!("{}%", *v as i32)),
        Value::Percents(v) => v.get(i).map(|v| format!("{}%", stream(*v))),
        Value::FloatOrPercent(v) => Some(decimal(v.value) + if v.percent { "%" } else { "" }),
        Value::FloatsOrPercents(v) => v.get(i).map(|v| decimal(v.value) + if v.percent { "%" } else { "" }),
        Value::Int(v) => Some(v.to_string()),
        Value::Ints(v) if index.is_none() && !def.nullable => Some(joined(v)),
        Value::Ints(v) => v.get(i).map(i32::to_string),
        Value::Bool(v) => Some(v.to_string()),
        Value::Bools(v) => v.get(i).map(|v| (*v != 0).to_string()),
        Value::Enum(v) => choice(*v),
        Value::Enums(v) => v.get(i).and_then(|v| choice(*v)),
        Value::String(v) => Some(v.clone()),
        Value::Strings(v) if index.is_none() && def.gui_flags == "serialized" => {
            Some(v.iter().map(|s| format!("{s};")).collect())
        }
        Value::Strings(v) => Some(v.get(i).cloned().unwrap_or_default()),
        _ => option.serialize().ok(),
    }
    .unwrap_or_else(|| cat.tr("Undefined").into())
}
/// The row of a setting, or `None` for one that is never published.
fn row(c: &DynamicConfig, key: String, base: &str, index: Option<usize>, group: &str, cat: &Language) -> Option<Row> {
    if publish::STRUCTURAL_KEYS.contains(&base) {
        return None;
    }
    let def = c.def().get(base)?;
    let label = if def.full_label.is_empty() { def.label } else { def.full_label };
    if label.is_empty() {
        return None;
    }
    let value = value_text(def, c.get(base), index, cat);
    let unit = if def.sidetext.is_empty() { "" } else { cat.tr(def.sidetext) };
    let unit = if unit == "%" && value.ends_with('%') { "" } else { unit };
    Some(Row {
        key,
        group: cat.tr(group).into(),
        label: cat.tr(label).into(),
        value,
        unit: unit.into(),
        need: Need::Setting,
        checked: false,
        dirty: false,
        shown: true,
    })
}

/// The nozzles of each extruder that have settings of their own.
fn nozzles(c: &DynamicConfig, extruder: usize) -> Vec<Volume> {
    let volumes = c.enums("nozzle_volume_type").and_then(|v| v.get(extruder)).copied();
    match volumes.and_then(Volume::from_i32).unwrap_or(Volume::Standard) {
        Volume::Hybrid => vec![Volume::Standard, Volume::HighFlow],
        volume => vec![volume],
    }
}
fn column(c: &DynamicConfig, columns: Columns, extruder: usize, volume: Volume) -> Option<usize> {
    let drive = c.enums("extruder_type").and_then(|v| v.get(extruder)).copied().and_then(Drive::from_i32)?;
    c.get_index_for_extruder(extruder as i32 + 1, columns, drive, volume, 1)
}
/// `short_nozzle_volume_name`
fn short_name(volume: Volume, cat: &Language) -> &str {
    let name = get_nozzle_volume_type_string(volume);
    let tag = match name {
        "Standard" => "SF",
        "High Flow" => "HF",
        "TPU High Flow" => "TPU HF",
        "E3D High Flow" => "E3D HF",
        "Extra High Flow" => "XHF",
        _ => return name,
    };
    cat.context("Nozzle flow type", tag)
}

const FILAMENT_GROUPS: [(&str, &[&str]); 2] = [
    (
        "Retraction",
        &[
            "filament_deretraction_speed",
            "filament_long_retractions_when_cut",
            "filament_retract_after_wipe",
            "filament_retract_before_wipe",
            "filament_retract_lift_above",
            "filament_retract_lift_below",
            "filament_retract_lift_enforce",
            "filament_retract_restart_extra",
            "filament_retract_when_changing_layer",
            "filament_retraction_distances_when_cut",
            "filament_retraction_length",
            "filament_retraction_minimum_travel",
            "filament_retraction_speed",
            "filament_wipe",
            "filament_wipe_distance",
            "filament_z_hop",
            "filament_z_hop_types",
        ],
    ),
    (
        "Retraction when switching material",
        &["filament_retract_length_toolchange", "filament_retract_restart_extra_toolchange"],
    ),
];

impl Choices {
    /// `dirty` holds the changed keys of the selected presets, and `names` those of the filaments.
    pub fn new(
        c: &DynamicConfig,
        model: &Model,
        names: &[String],
        bambu: bool,
        dirty: &BTreeSet<String>,
        cat: &Language,
    ) -> Self {
        let mut out = Self { pages: vec![], components: BTreeMap::new() };
        out.printer(c, bambu, cat);
        out.filaments(c, model, names, cat);
        out.process(c, bambu, cat);
        for page in &mut out.pages {
            for row in page.rows.iter_mut().filter(|r| r.need == Need::Setting) {
                row.dirty = dirty.contains(&row.key)
                    || page.area == Area::Filament && dirty.contains(&format!("{}#{}", row.key, page.slot));
                row.checked = row.dirty;
            }
        }
        out
    }
    fn printer(&mut self, c: &DynamicConfig, bambu: bool, cat: &Language) {
        let count = c.floats("nozzle_diameter").map_or(1, |v| v.len().max(1));
        let mut added = BTreeSet::new();
        for extruder in 0..count {
            let title = match (count, bambu, extruder) {
                (1, ..) => cat.tr("Extruder").to_owned(),
                (_, true, 0) => cat.tr("Left Extruder").to_owned(),
                (_, true, 1) => cat.tr("Right Extruder").to_owned(),
                _ => format!("{} {}", cat.tr("Extruder"), extruder + 1),
            };
            let mut page = Page::new(Area::Printer, title, extruder);
            let at = column(c, MACHINE, extruder, nozzles(c, extruder)[0]).unwrap_or(extruder);
            for (group, options) in [("Retraction", publish::RETRACTION_OPTIONS), ("Z-Hop", publish::Z_HOP_OPTIONS)] {
                let keys: BTreeSet<_> = options.iter().map(|(key, _)| *key).collect();
                for base in keys {
                    let key = format!("{base}#{at}");
                    if added.insert(key.clone()) {
                        page.rows.extend(row(c, key, base, Some(at), group, cat));
                    }
                }
            }
            if !page.rows.is_empty() {
                self.pages.push(page);
            }
        }
    }
    fn filaments(&mut self, c: &DynamicConfig, model: &Model, names: &[String], cat: &Language) {
        let slots = c.strings("filament_colour").map_or(0, <[String]>::len).max(names.len());
        for slot in used_slots(c, model).into_iter().filter(|slot| *slot < slots) {
            if flag(c, "filament_is_mixed", slot) {
                let mut page = Page::new(Area::Filament, mixed_label(c, slot, cat), slot);
                page.mixed = true;
                self.pages.push(page);
                self.components
                    .insert(slot, components(c, slot).iter().filter_map(|id| (*id as usize).checked_sub(1)).collect());
                continue;
            }
            let kind = element(c, "filament_type", slot);
            let title = match names.get(slot).map(String::as_str).filter(|s| !s.is_empty()) {
                Some(name) => name,
                None if !kind.is_empty() => kind,
                None => cat.tr("Material"),
            };
            let mut page = Page::new(Area::Filament, title.into(), slot);
            for (key, label, value, need) in [
                ("filament_colour", "Color", color(c, slot), Need::Color),
                ("filament_type", "Type", publish::normalize_filament_type(kind), Need::Type),
            ] {
                page.rows.push(Row {
                    key: key.into(),
                    group: cat.tr("Material").into(),
                    label: cat.tr(label).into(),
                    value: value.into(),
                    unit: String::new(),
                    need,
                    checked: false,
                    dirty: false,
                    shown: true,
                });
            }
            let resolved = publish::resolved_column(c, slot).column.unwrap_or(slot);
            for (group, keys) in FILAMENT_GROUPS {
                for key in keys {
                    let at = if FILAMENT_OPTIONS_WITH_VARIANT.contains(key) { resolved } else { slot };
                    let at = if c.get(key).and_then(ConfigOption::len).is_some_and(|n| at < n) { at } else { 0 };
                    page.rows.extend(row(c, (*key).into(), key, Some(at), group, cat));
                }
            }
            self.pages.push(page);
        }
    }
    fn process(&mut self, c: &DynamicConfig, bambu: bool, cat: &Language) {
        let count = c.floats("nozzle_diameter").map_or(1, |v| v.len().max(1));
        // One page per nozzle for the settings that extruders do not share.
        let mut extruders = vec![];
        for extruder in 0..count {
            for volume in nozzles(c, extruder) {
                let Some(at) = column(c, PROCESS, extruder, volume) else { continue };
                let title = match (count, extruder) {
                    (1, _) => cat.tr("Extruder").to_owned(),
                    (2, 0) if bambu => format!("{} {}", cat.tr("Left"), short_name(volume, cat)),
                    (2, _) if bambu => format!("{} {}", cat.tr("Right"), short_name(volume, cat)),
                    _ => format!("T{} {}", extruder + 1, short_name(volume, cat)),
                };
                extruders.push((at, Page::new(Area::Process, title, extruder)));
                if count == 1 {
                    break;
                }
            }
        }
        let mut groups: Vec<(&str, &str, BTreeSet<&str>)> = vec![];
        for (page, group, key) in crate::settings::fields("Process") {
            match groups.last_mut().filter(|g| (g.0, g.1) == (page, group)) {
                Some(g) => {
                    g.2.insert(key);
                }
                None => groups.push((page, group, BTreeSet::from([key]))),
            }
        }
        let mut pages: Vec<(&str, Page)> = vec![];
        let mut added = BTreeSet::new();
        for (name, group, keys) in groups {
            for key in keys {
                if !extruders.is_empty() && PRINT_OPTIONS_WITH_VARIANT.contains(&key) {
                    for (at, page) in &mut extruders {
                        let id = format!("{key}#{at}");
                        if added.insert(id.clone()) {
                            page.rows.extend(row(c, id, key, Some(*at), group, cat));
                        }
                    }
                    continue;
                }
                if !added.insert(key.into()) {
                    continue;
                }
                let Some(row) = row(c, key.into(), key, None, group, cat) else { continue };
                match pages.iter_mut().find(|p| p.0 == name) {
                    Some(page) => page.1.rows.push(row),
                    None => {
                        let mut page = Page::new(Area::Process, cat.tr(name).into(), 0);
                        page.rows.push(row);
                        pages.push((name, page));
                    }
                }
            }
        }
        self.pages.extend(extruders.into_iter().map(|(_, page)| page).filter(|page| !page.rows.is_empty()));
        self.pages.extend(pages.into_iter().map(|(_, page)| page));
        for page in self.pages.iter_mut().filter(|p| p.area == Area::Process) {
            // Settings of one group stay together when other pages contribute to it.
            let mut order = vec![];
            for row in &page.rows {
                if !order.contains(&row.group) {
                    order.push(row.group.clone());
                }
            }
            page.rows.sort_by_key(|row| order.iter().position(|g| *g == row.group));
        }
    }

    fn component(&mut self, slot: usize) -> Option<&mut Page> {
        self.pages.iter_mut().find(|p| p.area == Area::Filament && !p.mixed && p.slot == slot)
    }
    /// A mixed filament publishes its components as a whole.
    pub fn enabled(&mut self, page: usize) {
        let page = &self.pages[page];
        if !(page.mixed && page.enabled) {
            return;
        }
        for slot in self.components[&page.slot].clone() {
            if let Some(page) = self.component(slot) {
                (page.enabled, page.full) = (true, true);
            }
        }
    }
    pub fn set_all(&mut self, on: bool) {
        for page in &mut self.pages {
            if !page.full {
                page.rows.iter_mut().for_each(|r| r.checked = on);
            }
            page.enabled = on && page.area == Area::Filament;
        }
        for i in 0..self.pages.len() {
            self.enabled(i);
        }
    }
    pub fn restore(&mut self, selection: &Selection) {
        for page in &mut self.pages {
            (page.enabled, page.full) = (false, false);
            page.rows.iter_mut().for_each(|r| r.checked = false);
        }
        for key in &selection.keys {
            let base = publish::base_key(key);
            let every = selection.legacy && key != base && PRINT_OPTIONS_WITH_VARIANT.contains(&base);
            for page in self.pages.iter_mut().filter(|p| p.area != Area::Filament) {
                let process = page.area == Area::Process;
                for row in &mut page.rows {
                    row.checked |= if every { process && publish::base_key(&row.key) == base } else { row.key == *key };
                }
            }
        }
        for entry in &selection.materials {
            let mixed = entry.is_mixed();
            let found = |p: &Page| p.area == Area::Filament && p.mixed == mixed && Some(p.slot) == entry.slot;
            let Some(i) = self.pages.iter().position(found) else { continue };
            self.pages[i].enabled = true;
            self.enabled(i);
            let page = &mut self.pages[i];
            if entry.full && !mixed {
                page.full = true;
                continue;
            }
            for key in &entry.keys {
                page.check(|r| r.need == Need::Setting && r.key == publish::base_key(key));
            }
            if entry.publish_type && !entry.required_type.is_empty() {
                page.check(|r| r.need == Need::Type);
            }
            if entry.publish_color && !entry.color.is_empty() {
                page.check(|r| r.need == Need::Color);
            }
        }
    }
    /// Updates which rows are shown. Returns the first page with one.
    pub fn filter(&mut self, filter: Filter, cat: &Language) -> Option<usize> {
        for page in &mut self.pages {
            let area = cat.tr(page.area.title());
            for row in &mut page.rows {
                row.shown = match filter {
                    Filter::Checked(want) => !page.full && row.checked == want,
                    Filter::Text(text) => {
                        text.is_empty()
                            || [area, &page.title, &row.group, &row.label, &row.value, &row.unit]
                                .join(" ")
                                .to_lowercase()
                                .contains(text)
                    }
                };
            }
        }
        self.pages.iter().position(|p| p.rows.iter().any(|r| r.shown))
    }
    pub fn missing(&self) -> Vec<Missing> {
        let mut out = vec![];
        for (&mix, slots) in &self.components {
            if !self.pages.iter().any(|p| p.mixed && p.slot == mix && p.enabled) {
                continue;
            }
            for &component in slots {
                let page = self.pages.iter().find(|p| p.area == Area::Filament && !p.mixed && p.slot == component);
                let Some(page) = page else { continue };
                let required = page.full || page.rows.iter().any(|r| r.need == Need::Type && r.checked);
                if !(page.enabled && required) {
                    out.push(Missing { mix, component, enabled: page.enabled });
                }
            }
        }
        out.sort();
        out
    }
    /// The keys and the filaments to write into the file.
    pub fn selection(&self, c: &DynamicConfig, bundle: Option<&PresetBundle>) -> Selection {
        let mut out = Selection::default();
        for page in &self.pages {
            let checked = page.rows.iter().filter(|r| r.checked);
            if page.area != Area::Filament {
                out.keys.extend(checked.map(|r| r.key.clone()));
                continue;
            }
            if !page.enabled {
                continue;
            }
            let text = |key| element(c, key, page.slot).to_owned();
            let mut entry = publish::Material {
                filament_type: text("filament_type"),
                filament_vendor: text("filament_vendor"),
                filament_id: text("filament_ids"),
                slot: Some(page.slot),
                ..Default::default()
            };
            let color = color(c, page.slot);
            if page.mixed {
                let keys: BTreeSet<_> = publish::MIXED_KEYS.iter().map(|k| (*k).to_owned()).collect();
                entry.keys = keys.into_iter().collect();
                (entry.publish_color, entry.color) = (!color.is_empty(), color.into());
                out.materials.push(entry);
                continue;
            }
            let preset = bundle.and_then(|b| b.filaments.find(b.filament_names.get(page.slot)?));
            if let Some(preset) = preset {
                (entry.setting_id, entry.preset_name) = (preset.setting_id.clone(), preset.name.clone());
            }
            if page.full {
                entry.full = true;
                entry.full_keys =
                    Kind::Filament.keys().filter(|k| !publish::STRUCTURAL_KEYS.contains(k)).map(Into::into).collect();
                entry.full_keys.push("filament_colour".into());
                entry.publish_type = true;
                entry.required_type = publish::normalize_filament_type(&entry.filament_type).into();
                (entry.publish_color, entry.color) = (!color.is_empty(), color.into());
                out.materials.push(entry);
                continue;
            }
            for row in checked {
                match row.need {
                    Need::Color => (entry.publish_color, entry.color) = (true, row.value.clone()),
                    Need::Type => (entry.publish_type, entry.required_type) = (true, row.value.clone()),
                    Need::Setting => entry.keys.push(row.key.clone()),
                }
            }
            if !entry.keys.is_empty() || entry.publish_type || entry.publish_color {
                out.materials.push(entry);
            }
        }
        out
    }
}
