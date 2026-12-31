//! Lays the settings of a published project over the receiver's own presets
//! (`PresetBundle::load_config_file_config` with a `PublishedConfig`).
use super::*;
use crate::{Kind, Preset, PresetBundle, PresetCollection, Result};
use orca_config::{
    mixer::parse_mixed_components,
    variants::{MACHINE, PROCESS},
};

/// `EnforcerBlockerType::ExtruderMax`
const MAX_SLOTS: usize = 32;
const VERSION: &str = "2.5.5";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Published {
    pub keys: Vec<String>,
    pub materials: Vec<Material>,
    /// Empty in files that do not carry them. Those import by position.
    pub printer_layout: ExtruderLayout,
    pub print_layout: ExtruderLayout,
}
/// What the user is told after loading, and where filament slots went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub skipped: Vec<String>,
    pub replacements: Vec<String>,
    /// Old and new slot. The caller renumbers the filaments of the model.
    pub relocations: BTreeMap<usize, usize>,
    /// The entries with their final slots.
    pub materials: Vec<Material>,
}

type Moves = Vec<(usize, usize)>;

fn strings<'a>(c: &'a mut DynamicConfig, key: &str) -> Option<&'a mut Vec<String>> {
    match &mut c.get_mut(key)?.value {
        Value::Strings(v) => Some(v),
        _ => None,
    }
}
fn ints<'a>(c: &'a mut DynamicConfig, key: &str) -> Option<&'a mut Vec<i32>> {
    match &mut c.get_mut(key)?.value {
        Value::Ints(v) => Some(v),
        _ => None,
    }
}
fn bools<'a>(c: &'a mut DynamicConfig, key: &str) -> Option<&'a mut Vec<u8>> {
    match &mut c.get_mut(key)?.value {
        Value::Bools(v) => Some(v),
        _ => None,
    }
}
fn set_slot(c: &mut DynamicConfig, key: &str, slot: usize, text: &str) {
    if let Some(cell) = strings(c, key).and_then(|v| v.get_mut(slot)) {
        text.clone_into(cell);
    }
}
fn first<'a>(c: &'a DynamicConfig, key: &str) -> &'a str {
    c.strings(key).and_then(<[String]>::first).map_or("", String::as_str)
}
/// Moves the cells of several slots at once. `clear` empties the slots they leave.
fn relocate(c: &mut DynamicConfig, key: &str, moves: &[(usize, usize)], clear: bool) {
    fn run<T: Clone + Default>(live: &mut Vec<T>, moves: &[(usize, usize)], clear: bool) {
        let old = live.clone();
        for &(from, to) in moves {
            if live.len() <= to {
                live.resize(to + 1, T::default());
            }
            live[to] = old.get(from).cloned().unwrap_or_default();
            if clear && from < live.len() {
                live[from] = T::default();
            }
        }
    }
    match c.get_mut(key).map(|o| &mut o.value) {
        Some(Value::Bools(v)) => run(v, moves, clear),
        Some(Value::Strings(v)) => run(v, moves, clear),
        Some(Value::Ints(v)) => run(v, moves, clear),
        _ => {}
    }
}

impl Material {
    fn family(&self) -> &str {
        match &*self.required_type {
            "" => normalize_filament_type(&self.filament_type),
            kind => kind,
        }
    }
    fn label(&self) -> &str {
        let fields = [&self.filament_id, &self.required_type, &self.filament_type];
        fields.into_iter().find(|s| !s.is_empty()).map_or("", |s| s)
    }
    /// How well a preset stands in for the author's: 5 is the same name, below 0 no match.
    fn score(&self, p: &Preset, resolved: Option<&str>) -> i32 {
        let name = &*self.preset_name;
        if !name.is_empty() && p.name == name || resolved.is_some_and(|r| r == p.name) {
            return 5;
        }
        let bare = material_base_name(name);
        if !bare.is_empty() && (p.alias == name || p.name == bare || p.alias == bare) {
            return 4;
        }
        if !self.setting_id.is_empty() && p.setting_id == self.setting_id {
            return 3;
        }
        if !self.filament_id.is_empty() && p.filament_id == self.filament_id {
            return 2;
        }
        let family = self.family();
        if family.is_empty() || normalize_filament_type(first(&p.config, "filament_type")) != family {
            return -1;
        }
        i32::from(!self.filament_vendor.is_empty() && first(&p.config, "filament_vendor") == self.filament_vendor)
    }
}

impl PresetCollection {
    /// The preset, with the user's unsaved changes when it is the selected one.
    fn current<'a>(&'a self, p: &'a Preset) -> &'a Preset {
        self.edited.as_ref().filter(|e| e.name == p.name).unwrap_or(p)
    }
    /// `find_preset2`: also looks for a generic material in the filament library.
    fn find_or_generic(&self, name: &str) -> Option<&Preset> {
        self.find(name).or_else(|| self.find(&generic_name(name)?))
    }
    /// `add_detached_preset`: a preset without parent that exists in this project only.
    fn add_detached(&mut self, base: &str, mut config: DynamicConfig, filament_id: &str) -> String {
        let mut name = base.to_owned();
        for i in 1.. {
            if !self.presets.contains_key(&name) {
                break;
            }
            name = if i == 1 { format!("{base} (Published)") } else { format!("{base} (Published {i})") };
        }
        config.insert("inherits", Value::String(String::new()));
        config.insert("filament_settings_id", Value::Strings(vec![name.clone()]));
        let preset = Preset {
            name: name.clone(),
            kind: Kind::Filament,
            vendor: None,
            alias: String::new(),
            renamed_from: vec![],
            filament_id: filament_id.to_owned(),
            setting_id: String::new(),
            description: String::new(),
            version: String::new(),
            config,
            excluded_from: BTreeSet::new(),
        };
        self.embedded.insert(name.clone(), VERSION.to_owned());
        self.presets.insert(name.clone(), preset);
        name
    }
}
/// "Bambu Generic PLA @X1C" gives "Generic PLA @System".
fn generic_name(name: &str) -> Option<String> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    name.match_indices("Generic").find_map(|(at, _)| {
        let before = &name[..at];
        let run = &before[before.trim_end_matches(word).len()..];
        if !(run.is_empty() || run.len() > 1 && run.ends_with('_')) {
            return None;
        }
        let rest = &name[at + "Generic".len()..];
        let text = rest.trim_ascii_start();
        let text = text.split('@').next().unwrap_or_default().trim_ascii_end();
        (rest.starts_with(|c: char| c.is_ascii_whitespace()) && !text.is_empty())
            .then(|| format!("Generic {text} @System"))
    })
}

/// Published keys applied so far, and those that never apply to a printer.
#[derive(Default)]
struct Keys<'a> {
    applied: BTreeSet<&'a str>,
    excluded: BTreeSet<&'a str>,
}

impl PresetBundle {
    pub fn is_mixed_filament(&self, slot: usize) -> bool {
        matches!(self.project_config.get("filament_is_mixed").map(|o| &o.value),
            Some(Value::Bools(v)) if v.get(slot).is_some_and(|b| *b != 0))
    }

    /// Applies the values in `source` that the author selected. `visible` tells whether the user
    /// has installed a filament.
    pub fn apply_published(
        &mut self,
        source: &DynamicConfig,
        published: &Published,
        visible: &dyn Fn(&Preset) -> bool,
    ) -> Result<Applied> {
        let mut source = source.clone();
        let filaments = source.strings("filament_colour").map_or(0, <[String]>::len);
        if filaments == 0 {
            return Err("Invalid configuration file: no filament colours".into());
        }
        source.remove("enable_filament_dynamic_map");
        // Files without a complete layout hold one column per slot.
        let mut self_index = source.ints("filament_self_index").unwrap_or_default().to_vec();
        if self_index.len() < filaments {
            self_index = (1..=filaments as i32).collect();
        }
        let mut variants = source.strings("filament_extruder_variant").unwrap_or_default().to_vec();
        if variants.len() < filaments {
            variants.resize(filaments, "Direct Drive Standard".into());
        }
        if source.has("extruder_variant_list") && variants.len() != self_index.len() {
            return Err("Invalid configuration file: filament variants do not match the filament slots".into());
        }
        source.insert("filament_extruder_variant", Value::Strings(variants));
        source.insert("filament_self_index", Value::Ints(self_index));
        for key in ["wipe_tower_x", "wipe_tower_y", "wipe_tower_rotation_angle"] {
            if let Some(o) = source.get(key) {
                self.project_config.get_or_create(key).ok_or("plate option")?.set(o)?;
            }
        }
        let nozzles = self.printers.selected()?.config.floats("nozzle_diameter").map_or(1, <[f64]>::len);
        self.fill_tool_changer(nozzles, visible)?;

        let printer = self.printers.selected()?;
        let process = self.prints.selected()?;
        let compatible: BTreeSet<_> = self
            .filaments
            .presets
            .values()
            .map(|p| self.filaments.current(p))
            .filter(|p| p.compatible_with(printer) && p.compatible_with(process))
            .map(|p| p.name.clone())
            .collect();

        let mut keys = Keys::default();
        let project = &self.project_config;
        let printer = &mut self.printers.edited.as_mut().ok_or("no printer selected")?.config;
        let process = &mut self.prints.edited.as_mut().ok_or("no process selected")?.config;
        apply_keys(process, &source, published, Some(printer), project, nozzles, &mut keys)?;
        apply_keys(printer, &source, published, None, project, nozzles, &mut keys)?;

        let mut out = Applied { materials: published.materials.clone(), ..Default::default() };
        let mut pass = MaterialPass {
            bundle: self,
            source,
            visible,
            compatible,
            resolved: BTreeMap::new(),
            changed: false,
            out: &mut out,
        };
        pass.run(filaments, nozzles)?;
        let changed = pass.changed;
        for key in &published.keys {
            let base = base_key(key);
            if !keys.applied.contains(&**key) && !STRUCTURAL_KEYS.contains(&base) && !keys.excluded.contains(base) {
                out.skipped.push(key.clone());
            }
        }
        if changed && let Some(name) = self.filament_names.first() {
            let name = self.installed_or_first(name, visible)?;
            self.filaments.select(&name, false)?;
        }
        Ok(out)
    }

    fn installed_or_first(&self, name: &str, visible: &dyn Fn(&Preset) -> bool) -> Result<String> {
        let all = &self.filaments;
        let installed = |p: &&Preset| all.is_embedded(&p.name) || visible(p);
        let p = all.find(name).filter(installed).or_else(|| all.ordered().find(installed));
        Ok(p.ok_or("no filament installed")?.name.clone())
    }

    /// `first_visible`: an installed PLA of the filament library, any other filament of it, or
    /// the first filament of all.
    fn fallback(&self, visible: &dyn Fn(&Preset) -> bool) -> Result<String> {
        let all = || self.filaments.ordered();
        let library = || all().filter(|p| p.vendor.as_deref() == Some(crate::LIBRARY) && visible(p));
        let p = library().find(|p| p.name.contains("PLA")).or_else(|| library().next()).or_else(|| all().next());
        Ok(p.ok_or("no filaments")?.name.clone())
    }

    /// A printer without shared nozzles has a filament for each of them.
    fn fill_tool_changer(&mut self, nozzles: usize, visible: &dyn Fn(&Preset) -> bool) -> Result<()> {
        let shared = self
            .printers
            .edited
            .as_ref()
            .is_some_and(|p| p.config.bool("single_extruder_multi_material").unwrap_or_default());
        if !shared && self.filament_names.len() < nozzles && !self.filament_names.is_empty() {
            for i in 0..self.filament_names.len() {
                if self.filaments.find(&self.filament_names[i]).is_none() {
                    self.filament_names[i] = self.fallback(visible)?;
                }
            }
            let last = self.filament_names[self.filament_names.len() - 1].clone();
            self.filament_names.resize(nozzles, last);
        }
        self.resize_flush(nozzles, None);
        let n = self.filament_names.len();
        let c = &mut self.project_config;
        let old = c.strings("filament_colour").map_or(0, <[String]>::len);
        if n > old {
            for key in ["filament_colour", "filament_colour_type"] {
                if let Some(v) = strings(c, key) {
                    // `ConfigOptionVector::resize` repeats the first value.
                    v.resize(n, v.first().cloned().unwrap_or_default());
                }
            }
            let colors = c.strings("filament_colour").unwrap_or_default().to_vec();
            if let Some(v) = strings(c, "filament_multi_colour") {
                *v = colors;
            }
            for (key, value) in [("filament_map", 1), ("filament_nozzle_map", 0), ("filament_volume_map", 0)] {
                if let Some(v) = ints(c, key) {
                    v.resize(n, value);
                }
            }
            c.resize_mixed_filament_metadata(old, n);
        }
        Ok(())
    }
}

/// `printer` is set for the process settings, which map by its extruders.
fn apply_keys<'a>(
    target: &mut DynamicConfig,
    source: &DynamicConfig,
    published: &'a Published,
    printer: Option<&DynamicConfig>,
    project: &DynamicConfig,
    nozzles: usize,
    done: &mut Keys<'a>,
) -> Result<()> {
    let is_printer = printer.is_none();
    let layout = if is_printer { &published.printer_layout } else { &published.print_layout };
    let by_identity = !layout.extruder_ids.is_empty() && (is_printer || nozzles >= 2);
    let mut collapsed = BTreeSet::new();
    for key in &published.keys {
        let base = base_key(key);
        if done.applied.contains(&**key) || STRUCTURAL_KEYS.contains(&base) {
            continue;
        }
        if is_printer && !is_printer_key(base) && Kind::Machine.keys().any(|k| k == base) {
            done.excluded.insert(base);
            continue;
        }
        let Some(src) = source.get(base) else { continue };
        let Some(dst) = target.get(base).filter(|d| d.option_type() == src.option_type()) else { continue };
        let (from, to) = match (src.len(), dst.len(), key.contains('#')) {
            (Some(have), Some(room), true) => {
                let Some(from) = key_index(key).filter(|i| *i < have) else { continue };
                let to = if by_identity {
                    let columns = if is_printer { MACHINE } else { PROCESS };
                    resolve_extruder(layout, from, printer.unwrap_or(target), project, target, columns)
                } else if room == 1 {
                    // One extruder takes the first value that was published.
                    collapsed.insert(base).then_some(0)
                } else {
                    Some(from)
                };
                let Some(to) = to.filter(|i| *i < room) else { continue };
                (from, to)
            }
            (a, b, false) if a == b => {
                let src = src.clone();
                target.get_mut(base).ok_or("target option")?.set(&src)?;
                done.applied.insert(key);
                continue;
            }
            _ => continue,
        };
        target.get_mut(base).ok_or("target option")?.set_at(src, to, from)?;
        done.applied.insert(key);
    }
    Ok(())
}

struct MaterialPass<'a> {
    bundle: &'a mut PresetBundle,
    source: DynamicConfig,
    visible: &'a dyn Fn(&Preset) -> bool,
    /// Filaments that suit the printer and the process, as they were before the import.
    compatible: BTreeSet<String>,
    resolved: BTreeMap<usize, String>,
    /// The presets in use changed.
    changed: bool,
    out: &'a mut Applied,
}
impl MaterialPass<'_> {
    fn run(&mut self, filaments: usize, nozzles: usize) -> Result<()> {
        let printer = &self.bundle.printers.selected()?.config;
        let capacity = if printer.bool("single_extruder_multi_material") == Some(false) && nozzles > 0 {
            nozzles
        } else {
            MAX_SLOTS
        };
        let grow = self
            .out
            .materials
            .iter()
            .filter(|m| m.is_mixed() || m.slot.is_some_and(|s| s < capacity))
            .filter_map(|m| Some(m.slot? + 1))
            .max()
            .unwrap_or(0);
        let published = !self.out.materials.is_empty();
        let (moves, tail) = self.place(capacity);
        // The original reports moves of the receiver's mixes here, although nothing moves.
        if !published {
            return Ok(());
        }
        self.resolve_names();
        let slots = self.bundle.filament_names.len().max(grow.min(filaments)).max(tail);
        let mut gaps = vec![];
        while self.bundle.filament_names.len() < slots {
            let slot = self.bundle.filament_names.len();
            if slot >= capacity && !self.out.materials.iter().any(|m| m.slot == Some(slot)) {
                gaps.push(slot);
            }
            let name = self.bundle.filament_names.last().ok_or("no filament selected")?.clone();
            self.bundle.filament_names.push(name);
        }
        self.separate_shared();
        self.grow_project(slots);
        self.bundle.fill_tool_changer(nozzles, self.visible)?;
        for (key, clear) in MIXED_KEYS.iter().map(|k| (*k, true)).chain(
            [
                "filament_colour",
                "filament_multi_colour",
                "filament_colour_type",
                "filament_map",
                "filament_nozzle_map",
                "filament_volume_map",
            ]
            .map(|k| (k, false)),
        ) {
            relocate(&mut self.bundle.project_config, key, &moves, clear);
        }
        // Slots that hold a mix in the end. A mix cannot be part of another.
        let mut mixed: BTreeSet<usize> = gaps.iter().copied().collect();
        mixed.extend(self.out.materials.iter().filter(|m| m.is_mixed() || m.mixed_placeholder).filter_map(|m| m.slot));
        mixed.extend((0..self.bundle.filament_names.len()).filter(|s| self.bundle.is_mixed_filament(*s)));
        let selected = self.bundle.filaments.selected()?.name.clone();
        let keeps_edits = self.bundle.filament_names.first().is_none_or(|n| *n == selected);
        let mut copies = BTreeMap::new();
        for entry in self.out.materials.clone() {
            self.apply(&entry, &mut mixed, keeps_edits, &mut copies)?;
        }
        for slot in gaps {
            if !self.bundle.is_mixed_filament(slot) {
                self.empty_mix(slot, &mut mixed);
                self.out.replacements.push(format!(
                    "slot {slot}: unassigned mixed filament (the printer's filament limit is {capacity})"
                ));
            }
        }
        Ok(())
    }

    /// Real filaments keep their slots. Mixes move behind them. Returns the moves of the
    /// receiver's own mixes and the number of slots that the moved ones need.
    fn place(&mut self, capacity: usize) -> (Moves, usize) {
        let bundle = &*self.bundle;
        let slots = bundle.filament_names.len();
        let fits = |slot: usize| slot < slots || slot < capacity;
        let c = &bundle.project_config;
        let colors = c.strings("filament_colour").map_or(0, <[String]>::len);
        let physical = colors - (0..colors).filter(|s| bundle.is_mixed_filament(*s)).count();
        let boundary = self
            .out
            .materials
            .iter()
            .filter(|m| !m.is_mixed())
            .filter_map(|m| m.slot.filter(|s| fits(*s)))
            .fold(physical, |b, s| b.max(s + 1));
        let mut next = boundary.max(slots);
        let mut moved = false;
        let mut own = vec![];
        for slot in (1..slots.min(boundary)).filter(|s| bundle.is_mixed_filament(*s)) {
            own.push((slot, next));
            self.out.relocations.insert(slot, next);
            self.out.replacements.push(format!("slot {slot} -> slot {next}: mixed filament"));
            next += 1;
            moved = true;
        }
        let mut incoming = vec![];
        for mut entry in std::mem::take(&mut self.out.materials) {
            let Some(slot) = entry.slot else {
                self.out.materials.push(entry);
                continue;
            };
            let mix = entry.is_mixed();
            let keep = if mix {
                bundle.is_mixed_filament(slot) && !own.iter().any(|(from, _)| *from == slot)
            } else {
                fits(slot)
            };
            if keep {
                self.out.materials.push(entry);
                continue;
            }
            let label = entry.label();
            if slot.max(next) >= MAX_SLOTS {
                let what = if mix { "mixed filament definition: " } else { "" };
                self.out.skipped.push(format!("material:{label} ({what}filament slot limit reached)"));
                continue;
            }
            if !mix && capacity < 2 {
                self.out.skipped.push(format!("material:{label} (the printer's filament limit is {capacity})"));
                continue;
            }
            let to = if mix { slot.max(next) } else { next };
            next = to + 1;
            if to != slot {
                entry.slot = Some(to);
                incoming.push((slot, to));
                self.out.relocations.insert(slot, to);
            }
            if !mix {
                entry.mixed_placeholder = true;
                moved = true;
                let place = if to == slot { format!("slot {to}") } else { format!("slot {slot} -> slot {to}") };
                self.out
                    .replacements
                    .push(format!("{place}: unassigned mixed filament (the printer's filament limit is {capacity})"));
            } else if to != slot {
                moved = true;
                self.out.replacements.push(format!("slot {slot} -> slot {to}: mixed filament"));
            }
            self.out.materials.push(entry);
        }
        if !incoming.is_empty() {
            for key in MIXED_KEYS {
                relocate(&mut self.source, key, &incoming, false);
            }
        }
        (own, if moved { next } else { 0 })
    }

    /// The author's own filament for each slot, among those there before the import.
    fn resolve_names(&mut self) {
        for m in self.out.materials.iter().filter(|m| !m.preset_name.is_empty()) {
            if let Some((slot, p)) = m.slot.zip(self.bundle.filaments.find_or_generic(&m.preset_name)) {
                self.resolved.entry(slot).or_insert_with(|| p.name.clone());
            }
        }
    }
    /// The best filament for an entry. Presets of `skip` do not count, and those that are not
    /// installed only when they are the author's own.
    fn best(&self, entry: &Material, compatible: bool, skip: &dyn Fn(&str) -> bool) -> Option<(i32, String)> {
        let resolved = entry.slot.and_then(|s| self.resolved.get(&s));
        let filaments = &self.bundle.filaments;
        let mut best: Option<(i32, &str)> = None;
        for p in filaments.ordered().map(|p| filaments.current(p)) {
            if compatible && !self.is_compatible(&p.name) || skip(&p.name) {
                continue;
            }
            let score = entry.score(p, resolved.map(String::as_str));
            if score > best.map_or(-1, |b| b.0) && (score >= 3 || self.is_visible(p)) {
                best = Some((score, &p.name));
            }
        }
        best.map(|(score, name)| (score, name.to_owned()))
    }
    /// Copies made by this import suit everything.
    fn is_compatible(&self, name: &str) -> bool {
        self.compatible.contains(name)
    }
    fn is_visible(&self, p: &Preset) -> bool {
        self.bundle.filaments.embedded.contains_key(&p.name) || (self.visible)(p)
    }

    /// Published values go into the preset of a slot, so two slots cannot share it.
    fn separate_shared(&mut self) {
        for slot in 1..self.bundle.filament_names.len() {
            let names = &self.bundle.filament_names;
            let mut entries = self.out.materials.iter().filter(|m| m.slot == Some(slot));
            if names.iter().filter(|n| **n == names[slot]).count() < 2
                || !entries.clone().any(|m| m.keys.iter().any(|k| !MIXED_KEYS.contains(&base_key(k))))
            {
                continue;
            }
            let Some(entry) = entries.next() else { continue };
            let used = |name: &str| names.iter().any(|n| n == name);
            let found = self.best(entry, true, &used).or_else(|| self.best(entry, false, &used)).map(|b| b.1);
            let filaments = &self.bundle.filaments;
            let any = || {
                let family = entry.family();
                filaments
                    .ordered()
                    .map(|p| filaments.current(p))
                    .filter(|p| self.is_visible(p) && !used(&p.name))
                    .find(|p| family.is_empty() || normalize_filament_type(first(&p.config, "filament_type")) == family)
                    .map(|p| p.name.clone())
            };
            let Some(name) = found.or_else(any) else { continue };
            self.out.replacements.push(format!("slot {slot}: {} -> {name}", names[slot]));
            self.bundle.filament_names[slot] = name;
            self.changed = true;
        }
    }

    fn preset_color(&self, p: Option<&Preset>) -> String {
        let color = p.map_or("", |p| first(&p.config, "filament_colour"));
        if !color.is_empty() {
            return color.to_owned();
        }
        let default = self.bundle.project_config.def().get("filament_colour").map(|d| d.default_option());
        match default.map(|o| o.value) {
            Some(Value::Strings(v)) => v.into_iter().next().unwrap_or_default(),
            _ => String::new(),
        }
    }
    fn grow_project(&mut self, slots: usize) {
        let filaments = &self.bundle.filaments;
        let old = self.bundle.project_config.strings("filament_colour").map_or(0, <[String]>::len);
        let seeds: Vec<_> = (old..slots)
            .map(|slot| {
                let mut entries = self.out.materials.iter().filter(|m| m.slot == Some(slot));
                entries.find_map(|m| m.required_color().map(str::to_owned)).unwrap_or_else(|| {
                    let p = filaments.find(&self.bundle.filament_names[slot]).map(|p| filaments.current(p));
                    self.preset_color(p)
                })
            })
            .collect();
        let c = &mut self.bundle.project_config;
        for key in ["filament_colour", "filament_multi_colour", "filament_colour_type"].iter().chain(MIXED_KEYS) {
            if let Some(v) = strings(c, key) {
                v.resize(v.len().max(slots), String::new());
            } else if let Some(v) = bools(c, key) {
                v.resize(v.len().max(slots), 0);
            }
        }
        for (key, value) in [("filament_map", 1), ("filament_nozzle_map", 0), ("filament_volume_map", 0)] {
            if let Some(v) = ints(c, key) {
                v.resize(v.len().max(slots), value);
            }
        }
        for (slot, seed) in (old..).zip(seeds) {
            set_slot(c, "filament_colour", slot, &seed);
            set_slot(c, "filament_multi_colour", slot, &seed);
            set_slot(c, "filament_colour_type", slot, "1");
        }
    }

    /// Marks a slot as a mix without components, which the user has to choose.
    fn empty_mix(&mut self, slot: usize, mixed: &mut BTreeSet<usize>) {
        if let Some(cell) = bools(&mut self.bundle.project_config, "filament_is_mixed").and_then(|v| v.get_mut(slot)) {
            *cell = 1;
        }
        mixed.insert(slot);
        self.changed = true;
    }
    fn reject_mix(&mut self, entry: &Material, slot: usize, reason: &str, mixed: &mut BTreeSet<usize>) {
        if entry.is_mixed() && !self.bundle.is_mixed_filament(slot) {
            self.empty_mix(slot, mixed);
            self.out.replacements.push(format!("slot {slot}: mixed filament definition could not be imported{reason}"));
        }
    }
    fn mix_error(&self, slot: usize, mixed: &BTreeSet<usize>) -> Option<&'static str> {
        let parts = parse_mixed_components(self.source.strings("filament_mixed_components")?.get(slot)?);
        if parts.len() < 2 {
            return Some("needs at least two components");
        }
        let slots = self.bundle.filament_names.len();
        let ok = |part: usize| (1..=slots).contains(&part) && !mixed.contains(&(part - 1));
        (!parts.iter().all(|p| ok(*p as usize))).then_some("components reference missing slots")
    }

    fn apply(
        &mut self,
        entry: &Material,
        mixed: &mut BTreeSet<usize>,
        keeps_edits: bool,
        copies: &mut BTreeMap<Vec<String>, String>,
    ) -> Result<()> {
        let Some(slot) = entry.slot.filter(|s| *s < self.bundle.filament_names.len()) else { return Ok(()) };
        if entry.mixed_placeholder {
            self.empty_mix(slot, mixed);
            return Ok(());
        }
        let Some(stored) = self.bundle.filaments.find(&self.bundle.filament_names[slot]) else {
            self.reject_mix(entry, slot, "", mixed);
            return Ok(());
        };
        let mut name = stored.name.clone();
        if entry.is_mixed()
            && let Some(error) = self.mix_error(slot, mixed)
        {
            self.out.skipped.push(format!("material:{} (mixed filament definition: {error})", entry.label()));
            self.reject_mix(entry, slot, &format!(" ({error})"), mixed);
            return Ok(());
        }
        if entry.full {
            return self.apply_copy(entry, slot, copies);
        }
        let edited =
            |b: &PresetBundle, name: &str| keeps_edits && b.filaments.edited.as_ref().is_some_and(|e| e.name == name);
        let mut wanted = true;
        if entry.publish_type && !entry.required_type.is_empty() {
            let filaments = &self.bundle.filaments;
            let p = if edited(self.bundle, &name) { filaments.current(stored) } else { stored };
            if normalize_filament_type(first(&p.config, "filament_type")) != entry.required_type {
                if let Some((score, replacement)) = self.replacement(entry, slot) {
                    let substitute = score < 2 && !(entry.filament_id.is_empty() && entry.filament_vendor.is_empty());
                    let note = if substitute { " (substitute)" } else { "" };
                    self.out.replacements.push(format!("slot {slot}: {name} -> {replacement}{note}"));
                    self.bundle.filament_names[slot].clone_from(&replacement);
                    name = replacement;
                    self.changed = true;
                } else {
                    let label = entry.label();
                    self.out.skipped.extend(entry.keys.iter().map(|key| format!("material:{label} ({key})")));
                    self.reject_mix(entry, slot, "", mixed);
                    wanted = false;
                }
            }
        }
        let in_edited = edited(self.bundle, &name);
        let mut config = std::mem::take(self.config(&name, in_edited)?);
        if let Some(color) = entry.required_color() {
            if !entry.is_mixed() {
                config.get_or_create("filament_colour").ok_or("filament colour")?;
                if let Some(v) = strings(&mut config, "filament_colour") {
                    v.resize(v.len().max(1), String::new());
                    color.clone_into(&mut v[0]);
                    self.changed = true;
                }
            }
            set_slot(&mut self.bundle.project_config, "filament_colour", slot, color);
            set_slot(&mut self.bundle.project_config, "filament_multi_colour", slot, color);
        }
        let result = if wanted { self.apply_values(entry, slot, &mut config) } else { Ok(()) };
        *self.config(&name, in_edited)? = config;
        result
    }
    /// The selected preset with its unsaved changes, or the stored one.
    fn config(&mut self, name: &str, edited: bool) -> Result<&mut DynamicConfig> {
        let filaments = &mut self.bundle.filaments;
        let preset = if edited { filaments.edited.as_mut() } else { filaments.presets.get_mut(name) };
        Ok(&mut preset.ok_or("filament preset")?.config)
    }
    /// A preset that no other slot uses wins over an equal one, a compatible one over any other.
    fn replacement(&self, entry: &Material, slot: usize) -> Option<(i32, String)> {
        let names = &self.bundle.filament_names;
        let used = |name: &str| names.iter().enumerate().any(|(s, n)| s != slot && n == name);
        [true, false].into_iter().find_map(|compatible| {
            let free = self.best(entry, compatible, &used);
            let any = self.best(entry, compatible, &|_| false);
            if any.as_ref().map(|b| b.0) > free.as_ref().map(|b| b.0) { any } else { free }
        })
    }

    fn apply_values(&mut self, entry: &Material, slot: usize, config: &mut DynamicConfig) -> Result<()> {
        let label = entry.label().to_owned();
        let mut skip = |text: String| self.out.skipped.push(format!("material:{label} ({text})"));
        for key in entry.keys.iter().filter(|k| MIXED_KEYS.contains(&base_key(k))) {
            let base = base_key(key);
            let src = self.source.get(base).filter(|s| s.len().is_some_and(|n| slot < n));
            let dst = self.bundle.project_config.get_mut(base);
            match src.zip(dst.filter(|d| d.len().is_some_and(|n| slot < n))) {
                Some((src, dst)) if src.option_type() == dst.option_type() => {
                    dst.set_at(src, slot, slot)?;
                    self.changed = true;
                }
                _ => skip(key.clone()),
            }
        }
        let self_index = self.source.ints("filament_self_index").unwrap_or_default();
        let variants = variant_list(&self.source).unwrap_or_default();
        for key in entry.keys.iter().filter(|k| !MIXED_KEYS.contains(&base_key(k))) {
            let base = base_key(key);
            if STRUCTURAL_KEYS.contains(&base) || is_layout(base) {
                continue;
            }
            let dst = config.get(base).filter(|d| d.len().is_some_and(|n| n > 0));
            let Some((src, len)) = self
                .source
                .get(base)
                .and_then(|s| Some((s, s.len()?)))
                .filter(|(s, _)| dst.is_some_and(|d| d.option_type() == s.option_type()))
            else {
                skip(key.clone());
                continue;
            };
            let (from, to) = match key_index(key) {
                Some(_) if !FILAMENT_OPTIONS_WITH_VARIANT.contains(&base) => {
                    skip(format!("{key}, not a per-variant key on this build"));
                    continue;
                }
                None if slot >= len => {
                    skip(key.clone());
                    continue;
                }
                None => (slot, 0),
                Some(i) if self_index.get(i).is_none_or(|id| *id as usize != slot + 1) || i >= variants.len() => {
                    skip(format!("{key}, file column {i} does not belong to this slot"));
                    continue;
                }
                Some(i) if i >= len => {
                    skip(format!("{key}, file column {i} is out of range"));
                    continue;
                }
                Some(i) => {
                    let Some(local) = match_variant(config, None, &variants[i]) else {
                        skip(format!("{key}, variant \"{}\" not in receiver preset", variants[i]));
                        continue;
                    };
                    (i, local)
                }
            };
            config.get_mut(base).ok_or("filament option")?.set_at(src, to, from)?;
            self.changed = true;
        }
        Ok(())
    }

    /// A fully published filament becomes a new preset inside the project.
    fn apply_copy(&mut self, entry: &Material, slot: usize, copies: &mut BTreeMap<Vec<String>, String>) -> Result<()> {
        let columns = columns_of(self.source.ints("filament_self_index").unwrap_or_default(), slot);
        let all = variant_list(&self.source).unwrap_or_default();
        let variants: Vec<_> = columns.iter().filter_map(|c| all.get(*c).cloned()).collect();
        // Two slots with the same filament share the copy.
        let mut id = vec![entry.setting_id.clone(), entry.preset_name.clone()];
        if entry.setting_id.is_empty() && entry.preset_name.is_empty() {
            id.push(slot.to_string());
        } else if !entry.filament_id.is_empty() {
            id.push(entry.filament_id.clone());
        }
        id.extend(variants.iter().cloned());
        let name = match copies.get(&id) {
            Some(name) => name.clone(),
            None => {
                let complete = !columns.is_empty() && variants.len() == columns.len();
                let config = self.copy_config(entry, slot, &columns, complete.then_some(variants))?;
                let mut base = material_base_name(&entry.preset_name);
                if base.is_empty() {
                    base = Some(entry.label()).filter(|s| !s.is_empty()).unwrap_or("Published Filament");
                }
                let name = self.bundle.filaments.add_detached(base, config, &entry.filament_id);
                self.compatible.insert(name.clone());
                copies.insert(id, name.clone());
                name
            }
        };
        let old = std::mem::replace(&mut self.bundle.filament_names[slot], name.clone());
        self.changed = true;
        self.out.replacements.push(format!("slot {slot}: {old} -> {name}"));
        let color = match entry.required_color() {
            Some(color) => color.to_owned(),
            None if name != old => self.preset_color(self.bundle.filaments.find(&name)),
            None => String::new(),
        };
        let c = &mut self.bundle.project_config;
        if !color.is_empty() {
            set_slot(c, "filament_colour", slot, &color);
            set_slot(c, "filament_multi_colour", slot, &color);
        }
        set_slot(c, "filament_colour_type", slot, "1");
        Ok(())
    }
    fn copy_config(
        &mut self,
        entry: &Material,
        slot: usize,
        columns: &[usize],
        variants: Option<Vec<String>>,
    ) -> Result<DynamicConfig> {
        let label = entry.label();
        let mut config =
            self.bundle.filaments.find(&self.bundle.filament_names[slot]).ok_or("filament preset")?.config.clone();
        let mut copied = BTreeSet::new();
        for key in &entry.full_keys {
            let base = base_key(key);
            if STRUCTURAL_KEYS.contains(&base) || is_layout(base) {
                continue;
            }
            let Some((src, len)) = self.source.get(base).and_then(|s| Some((s, s.len()?))) else { continue };
            let Some(dst) =
                config.get_mut(base).filter(|d| d.len().is_some_and(|n| n > 0) && d.option_type() == src.option_type())
            else {
                self.out.skipped.push(format!("material:{label} ({base})"));
                continue;
            };
            if FILAMENT_OPTIONS_WITH_VARIANT.contains(&base) {
                if variants.is_some() && columns.iter().all(|c| *c < len) {
                    dst.resize(columns.len(), None)?;
                    for (to, from) in columns.iter().enumerate() {
                        dst.set_at(src, to, *from)?;
                    }
                    copied.insert(base);
                }
            } else if slot < len {
                dst.set_at(src, 0, slot)?;
            }
        }
        if let Some(variants) = variants {
            // Values the file did not bring would get the names of the author's variants.
            let own = variant_list(&config).unwrap_or_default();
            let same = own.len() <= 1 || own == variants;
            let stale: Vec<_> = config
                .iter()
                .filter(|(k, o)| {
                    *k != "filament_extruder_variant"
                        && FILAMENT_OPTIONS_WITH_VARIANT.contains(k)
                        && !copied.contains(k)
                        && o.len().is_some_and(|n| !same || n != columns.len())
                })
                .map(|(k, _)| k.to_owned())
                .collect();
            for key in stale {
                self.out.skipped.push(format!("material:{label} ({key}, the file carries no value for its variant)"));
                config.remove(&key);
            }
            if let Some(v) = strings(&mut config, "filament_extruder_variant") {
                *v = variants;
            }
        }
        if let Some(color) = entry.required_color() {
            config.get_or_create("filament_colour").ok_or("filament colour")?;
            if let Some(v) = strings(&mut config, "filament_colour") {
                v.resize(v.len().max(1), String::new());
                color.clone_into(&mut v[0]);
            }
        }
        make_universal(&mut config);
        Ok(config)
    }
}
/// The keys that describe the columns are no values themselves.
fn is_layout(base: &str) -> bool {
    matches!(base, "filament_extruder_variant" | "filament_self_index")
}
