//! FFF configuration composition and project state (PresetBundle.cpp).
use super::*;
use orca_config::{
    enums::{ConfigEnum, NozzleVolumeType},
    escape::escape_strings,
    variants::{FILAMENT, MACHINE, PROCESS},
};
const PROJECT: &[&str] = &[
    "flush_volumes_vector",
    "flush_volumes_matrix",
    "filament_colour",
    "filament_colour_type",
    "filament_multi_colour",
    "wipe_tower_x",
    "wipe_tower_y",
    "curr_bed_type",
    "flush_multiplier",
    "flush_multiplier_fast",
    "prime_volume_mode",
    "nozzle_volume_type",
    "filament_map_mode",
    "filament_map",
    "filament_volume_map",
    "filament_nozzle_map",
    "has_filament_switcher",
    "enable_filament_dynamic_map",
    "filament_is_mixed",
    "filament_mixed_components",
    "filament_mixed_sublayer_ratios",
    "filament_mixed_gradient",
    "filament_mixed_gradient_range",
    "filament_mixed_gradient_curve",
    "filament_mixed_gradient_per_part",
];

// FilamentDevValueSplitter. Older projects lack counts, so use local lengths
// when they add up, then try distributing the remaining values equally.
fn slot_range(
    c: &DynamicConfig,
    coll: &PresetCollection,
    names: &[String],
    key: &str,
    slot: usize,
    total: usize,
) -> Option<(usize, usize)> {
    let n = names.len();
    if FILAMENT_OPTIONS_WITH_VARIANT.contains(&key) {
        let indices = c.ints("filament_self_index")?;
        if indices.len() != total {
            return None;
        }
        let start = indices.iter().position(|&id| id == slot as i32 + 1)?;
        return Some((start, indices[start..].iter().take_while(|&&id| id == slot as i32 + 1).count()));
    }
    if !FILAMENT_DEV_OPTIONS.contains(&key) {
        return None;
    }
    let saved = c
        .strings("filament_dev_value_count")
        .unwrap_or_default()
        .iter()
        .filter_map(|s| s.split_once(':'))
        .find(|(k, _)| *k == key)
        .and_then(|(_, s)| s.split(',').map(|v| v.parse::<usize>().ok().filter(|&x| x > 0)).collect::<Option<Vec<_>>>())
        .filter(|v| v.len() == n && v.iter().copied().try_fold(0usize, usize::checked_add) == Some(total));
    let counts = saved.unwrap_or_else(|| {
        let mut counts: Vec<_> =
            names.iter().map(|name| coll.find(name).and_then(|p| p.config.get(key)?.len()).unwrap_or(0)).collect();
        let known: usize = counts.iter().sum();
        let unknown = counts.iter().filter(|&&x| x == 0).count();
        if known < total && unknown > 0 && (total - known).is_multiple_of(unknown) {
            for value in &mut counts {
                if *value == 0 {
                    *value = (total - known) / unknown;
                }
            }
        }
        if counts.iter().sum::<usize>() != total || counts.contains(&0) {
            if total.is_multiple_of(n) { counts.fill(total / n) } else { counts.clear() }
        }
        counts
    });
    let size = *counts.get(slot)?;
    Some((counts[..slot].iter().sum(), size))
}

fn group(out: &mut DynamicConfig, key: &str, values: Vec<String>) {
    if values.iter().any(|s| !s.is_empty()) {
        out.insert(key, Value::Strings(values))
    }
}
impl PresetBundle {
    pub fn select_printer(&mut self, name: &str) -> Result<()> {
        self.select_visible_printer(name, |_| true)
    }
    pub(super) fn update_compatible_selections(&mut self, visible: impl Fn(&Preset) -> bool) -> Result<()> {
        let printer = self.printers.selected()?;
        let process = self
            .prints
            .replacement(printer, None, printer.config.string("default_print_profile").unwrap_or_default())
            .ok_or("no compatible process")?
            .name
            .clone();
        self.prints.select(&process, false)?;
        self.update_compatible_filaments(visible)
    }

    pub fn select_visible_printer(&mut self, name: &str, visible: impl Fn(&Preset) -> bool) -> Result<()> {
        self.printers.select(name, false)?;
        self.update_compatible_selections(visible)
    }

    pub fn update_compatible_filaments(&mut self, visible: impl Fn(&Preset) -> bool) -> Result<()> {
        let printer = self.printers.selected()?;
        let process = self.prints.selected()?;
        let visible = |p: &Preset| p.name != DEFAULT_FILAMENT && visible(p);
        let preferred: Vec<_> =
            printer.config.strings("default_filament_profile").unwrap_or_default().iter().map(String::as_str).collect();
        let next = self.filaments.preferred_replacement(printer, Some(process), &preferred, visible);
        let filament = if let Some(next) = next {
            next.name.clone()
        } else {
            self.filaments.insert_default_filament();
            DEFAULT_FILAMENT.into()
        };
        self.filaments.select(&filament, false)?;
        if self.filament_names.len() <= 1 {
            self.filament_names = vec![filament.clone()];
        } else {
            for (i, name) in self.filament_names.iter_mut().enumerate() {
                let old = self.filaments.find(name);
                let compatible = |p: &Preset| p.compatible_with(printer) && p.compatible_with(process);
                let preference = preferred.get(i).or(preferred.first()).copied().unwrap_or_default();
                let next = old.filter(|p| compatible(p) && p.name != DEFAULT_FILAMENT).or_else(|| {
                    self.filaments
                        .ordered()
                        .filter(|p| visible(p) && compatible(p))
                        .min_by_key(|p| -PresetCollection::match_quality(old, p, &[preference], false))
                });
                *name = next.map_or_else(|| filament.clone(), |p| p.name.clone());
            }
        }

        let nozzles = printer.config.floats("nozzle_diameter").map_or(1, |v| v.len().max(1));
        let minimum = if printer.config.bool("single_extruder_multi_material") == Some(true) { 1 } else { nozzles };
        let old_slots = self.filament_names.len();
        let slots = old_slots.max(minimum);
        let last = self.filament_names.last().cloned().unwrap_or(filament);
        self.filament_names.resize(slots, last);
        let c = &mut self.project_config;
        if c.strings("filament_colour").is_some_and(|colors| !colors.is_empty() && colors.len() < slots) {
            for key in ["filament_colour", "filament_colour_type"] {
                if let Some(opt) = c.get_mut(key).filter(|opt| !opt.is_empty()) {
                    opt.resize(slots, None)?;
                }
            }
            let colors = c.strings("filament_colour").unwrap_or_default().to_vec();
            c.insert("filament_multi_colour", Value::Strings(colors));
            c.resize_mixed_filament_metadata(old_slots, slots);
        }
        self.resize_flush(nozzles, None);
        Ok(())
    }
    pub fn resize_flush(&mut self, nozzles: usize, deleted: Option<usize>) {
        let n = self.filament_names.len();
        let c = &mut self.project_config;
        let mut mult = c.floats("flush_multiplier").unwrap_or_default().to_vec();
        let old_nozzles = mult.len().max(1);
        mult.resize(nozzles, 1.);
        c.insert("flush_multiplier", Value::Floats(mult));
        let old = c.floats("flush_volumes_matrix").unwrap_or_default();
        if old.len() == n * n * nozzles {
            return;
        }
        let size = (old.len() / old_nozzles).isqrt();
        let mut pairs = c.floats("flush_volumes_vector").unwrap_or_default().to_vec();
        while pairs.len() < 2 * n {
            pairs.push(pairs.get(pairs.len() % 2).copied().unwrap_or(140.));
        }
        pairs.truncate(2 * n);
        let mut matrix = Vec::with_capacity(n * n * nozzles);
        let index = |i: usize| i + usize::from(deleted.is_some_and(|d| i >= d));
        for k in 0..nozzles {
            for i in 0..n {
                for j in 0..n {
                    matrix.push(if k < old_nozzles && index(i) < size && index(j) < size {
                        old[(k * size + index(i)) * size + index(j)]
                    } else if i == j {
                        0.
                    } else {
                        pairs[2 * i] + pairs[2 * j + 1]
                    });
                }
            }
        }
        c.insert("flush_volumes_vector", Value::Floats(pairs));
        c.insert("flush_volumes_matrix", Value::Floats(matrix));
    }
    pub(super) fn remove_host_settings(c: &mut DynamicConfig) {
        for k in [
            "print_host",
            "print_host_webui",
            "printhost_apikey",
            "printhost_cafile",
            "printhost_user",
            "printhost_password",
            "printhost_port",
        ] {
            c.remove(k);
        }
    }
    pub fn full_config_secure(&self) -> Result<DynamicConfig> {
        let mut c = self.full_config(false)?;
        Self::remove_host_settings(&mut c);
        // Projects loaded without a sidebar snapshot still need its two zero-count entries.
        let mut counts = self.extruder_ams_count.clone();
        counts.resize(counts.len().max(2), String::new());
        counts.iter_mut().filter(|c| c.is_empty()).for_each(|c| *c = "1#0|4#0".into());
        c.insert("extruder_ams_count", Value::Strings(counts));
        Ok(c)
    }
    pub fn full_config(&self, apply_extruder: bool) -> Result<DynamicConfig> {
        let printer = self.printers.selected()?;
        let process = self.prints.selected()?;
        let mut out = DynamicConfig::full_print_config();
        out.merge(&process.config);
        out.merge(&Kind::Filament.defaults());
        out.merge(&printer.config);
        out.merge(&self.project_config);
        let n = self.filament_names.len().max(1);
        let mut maps = out.ints("filament_map").unwrap_or_default().to_vec();
        maps.resize(n, 1);
        let (different, count) = out.support_different_extruders();
        let (total, volumes) = out.get_extruder_nozzle_volume_count(count);
        let adapt = apply_extruder && (different || count > 1);
        if adapt {
            for cols in [
                orca_config::variants::Columns { pairs: &[], ..MACHINE },
                orca_config::variants::Columns { keys: &[], ..MACHINE },
                PROCESS,
            ] {
                out.update_values_to_printer_extruders(&out.clone(), cols, &volumes, total, None)?;
            }
        }
        let mut presets = vec![process];
        let mut configs = vec![];
        let mut ids = vec![];
        let mut indices = vec![];
        for (i, &map) in maps.iter().enumerate() {
            let selected = self.filaments.selected()?;
            let f = if n == 1 || self.filament_names[i] == selected.name {
                selected
            } else {
                self.filaments.find(&self.filament_names[i]).ok_or("unknown filament")?
            };
            presets.push(f);
            ids.push(f.filament_id.clone());
            let mut c = f.config.clone();
            if adapt || (apply_extruder && c.has_multi_variant_filament()) {
                let volume = out
                    .ints("filament_volume_map")
                    .filter(|v| v.len() == n)
                    .and_then(|v| NozzleVolumeType::from_i32(v[i]))
                    .unwrap_or(NozzleVolumeType::Standard);
                c.update_values_to_printer_extruders(&out, FILAMENT, &volumes, total, Some((map as usize, volume)))?;
            }
            indices.extend(std::iter::repeat_n(i as i32 + 1, c.strings(FILAMENT.variant).map_or(1, <[String]>::len)));
            configs.push(c);
        }
        if n == 1 {
            out.merge(&configs[0]);
        } else {
            for k in Kind::Filament.keys().filter(|k| !matches!(*k, "compatible_prints" | "compatible_printers")) {
                let sources: Vec<_> = configs.iter().filter_map(|f| f.get(k)).collect();
                let Some(first) = sources.first() else { continue };
                let mut value = (*first).clone();
                if value.is_vector() {
                    if apply_extruder {
                        value.set_from_fronts(&sources)?
                    } else {
                        for opt in &sources[1..] {
                            value.append(opt)?
                        }
                    }
                }
                out.insert(k, value);
            }
            if !apply_extruder {
                let counts = FILAMENT_DEV_OPTIONS
                    .iter()
                    .filter_map(|k| {
                        let lengths =
                            configs.iter().map(|c| Some(c.get(k)?.len()?.to_string())).collect::<Option<Vec<_>>>()?;
                        Some(format!("{k}:{}", lengths.join(",")))
                    })
                    .collect();
                out.insert("filament_dev_value_count", Value::Strings(counts));
            }
        }
        if n == 1 || !apply_extruder {
            out.insert("filament_self_index", Value::Ints(indices));
        }
        for k in [
            "compatible_prints",
            "compatible_prints_condition",
            "compatible_printers",
            "compatible_printers_condition",
            "inherits",
            "different_settings_to_system",
        ] {
            out.remove(k);
        }
        for k in ["support_filament", "support_interface_filament", "wipe_tower_filament"] {
            if let Some(v) = out.int(k) {
                out.insert(k, Value::Int(v.clamp(0, n as i32)));
            }
        }
        for k in [
            "outer_wall_filament_id",
            "inner_wall_filament_id",
            "sparse_infill_filament_id",
            "internal_solid_filament_id",
            "top_surface_filament_id",
            "bottom_surface_filament_id",
        ] {
            if out.int(k).is_some_and(|v| v < 0 || v > n as i32) {
                out.insert(k, Value::Int(0));
            }
        }
        out.insert("print_settings_id", Value::String(process.name.clone()));
        out.insert("printer_settings_id", Value::String(printer.name.clone()));
        out.insert("filament_settings_id", Value::Strings(self.filament_names.clone()));
        out.insert("filament_ids", Value::Strings(ids));
        out.insert("filament_map", Value::Ints(maps));
        group(
            &mut out,
            "compatible_machine_expression_group",
            presets
                .iter()
                .map(|p| p.config.string("compatible_printers_condition").unwrap_or_default().into())
                .collect(),
        );
        group(
            &mut out,
            "compatible_process_expression_group",
            presets[1..]
                .iter()
                .map(|p| p.config.string("compatible_prints_condition").unwrap_or_default().into())
                .collect(),
        );
        presets.push(printer);
        group(&mut out, "inherits_group", presets.iter().map(|p| p.inherits().into()).collect());
        group(&mut out, "different_settings_to_system", self.changed_settings(&presets));
        group(
            &mut out,
            "print_compatible_printers",
            process.config.strings("compatible_printers").unwrap_or_default().to_vec(),
        );
        out.insert("extruder_ams_count", Value::Strings(self.extruder_ams_count.clone()));
        Ok(out)
    }
    /// The settings of each preset that its system preset has with another value.
    fn changed_settings(&self, presets: &[&Preset]) -> Vec<String> {
        let names = ["inherits", "print_settings_id", "printer_settings_id", "filament_settings_id"];
        let changes = presets.iter().map(|p| {
            let base = self.collection(p.kind).find(if p.vendor.is_some() { &p.name } else { p.inherits() })?;
            let keys = p.config.diff(&base.config).into_iter().filter(|k| !names.contains(&k.as_str()));
            Some(escape_strings(&keys.collect::<Vec<_>>()))
        });
        changes.map(Option::unwrap_or_default).collect()
    }
    /// Lists the changed settings of the process, the filaments and the printer in a project, after an edit.
    pub fn list_changes(&self, project: &mut DynamicConfig) -> Result<()> {
        let mut presets = vec![self.prints.selected()?];
        let filament = self.filaments.selected()?;
        for name in &self.filament_names {
            let chosen = self.filament_names.len() == 1 || *name == filament.name;
            presets.push(if chosen { filament } else { self.filaments.find(name).ok_or("unknown filament")? });
        }
        presets.push(self.printers.selected()?);
        project.remove("different_settings_to_system");
        group(project, "different_settings_to_system", self.changed_settings(&presets));
        Ok(())
    }
    /// Whether the printer offers short purging because it has several nozzles for one head, and fast purging.
    pub fn purge_modes(&self) -> [bool; 2] {
        let Some(printer) = &self.printers.edited else { return [false; 2] };
        let nozzles = printer.config.ints("extruder_max_nozzle_count").unwrap_or_default();
        let fast = printer.config.bool("support_fast_purge_mode").unwrap_or_default();
        [nozzles.iter().any(|n| *n > 1 && *n != orca_config::option::NIL_INT), fast]
    }
    /// Keep the enum names when the project configuration is serialized to 3MF.
    pub fn set_purge_mode(&mut self, mode: orca_config::enums::PrimeVolumeMode) {
        self.project_config.insert(
            "prime_volume_mode",
            orca_config::ConfigOption {
                value: Value::Enum(mode as i32),
                nullable: false,
                enum_map: Some(orca_config::enums::PrimeVolumeMode::MAP),
            },
        );
    }

    /// Resets a mode of a project that this printer does not have (`TabPrinter::on_preset_loaded`).
    pub fn limit_purge_mode(&mut self) -> bool {
        use orca_config::enums::PrimeVolumeMode as Mode;
        let [saving, fast] = self.purge_modes();
        let known = match self.project_config.enumeration::<Mode>("prime_volume_mode") {
            Some(Mode::Saving) => saving,
            Some(Mode::Fast) => fast,
            _ => true,
        };
        if !known {
            self.set_purge_mode(Mode::Default);
        }
        !known
    }
    pub fn config_from_gcode(&self, bytes: &[u8], ctx: &mut SubstitutionContext) -> Result<DynamicConfig> {
        let mut base = DynamicConfig::full_print_config();
        base.merge(&self.project_config);
        let mut c = base.clone();
        c.load_gcode(bytes, ctx)?;
        for (k, opt) in base.iter() {
            if !opt.is_empty() && matches!(c.get(k).map(|o|&o.value),Some(Value::Enums(v)) if v.is_empty()) {
                c.insert(k, opt.clone());
            }
        }
        normalize(&mut c)?;
        // The G-code table already includes the multiplier. Undo it once on import.
        let fast = c.enumeration::<orca_config::enums::PrimeVolumeMode>("prime_volume_mode")
            == Some(orca_config::enums::PrimeVolumeMode::Fast);
        let mult =
            c.floats(if fast { "flush_multiplier_fast" } else { "flush_multiplier" }).unwrap_or_default().to_vec();
        let block = c.strings("filament_colour").unwrap_or_default().len().pow(2);
        if block > 1
            && let Some(Value::Floats(matrix)) = c.get_mut("flush_volumes_matrix").map(|o| &mut o.value)
            && block.checked_mul(mult.len()) == Some(matrix.len())
        {
            for (chunk, m) in matrix.chunks_exact_mut(block).zip(mult) {
                if m > 0. {
                    for value in chunk {
                        *value /= m;
                    }
                }
            }
        }
        Ok(c)
    }
    /// Export project settings without machine credentials.
    pub fn export_config_file(&self, path: &Path) -> Result<()> {
        let json = self.full_config_secure()?.to_json("project_settings", "project", "02.08.01.55")?;
        collection::write_atomic(path, json.as_bytes())
    }
    pub fn load_config_file(&mut self, path: &Path, ctx: &mut SubstitutionContext) -> Result<()> {
        let bytes = fs::read(path)?;
        let mut c = DynamicConfig::default();
        match path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
            "gcode" | "gco" | "g" => c = self.config_from_gcode(&bytes, ctx)?,
            "ini" => c.load_ini(std::str::from_utf8(&bytes)?, ctx)?,
            _ => {
                c.load_json(&bytes, ctx, true)?;
            }
        }
        self.load_config(&c)
    }
    pub fn load_config(&mut self, c: &DynamicConfig) -> Result<()> {
        let mut names = c.strings("filament_settings_id").unwrap_or_default().to_vec();
        let slots = c.strings("filament_colour").map_or(1, <[String]>::len);
        while names.len() < slots.max(1) {
            names.push(format!("External filament {}", names.len() + 1))
        }
        for (i, name) in names.iter_mut().enumerate() {
            if name.is_empty() {
                *name = format!("External filament {}", i + 1);
            }
        }
        for kind in Kind::ALL {
            let coll = self.collection_mut(kind);
            let ids = match kind {
                Kind::Machine => vec![c.string("printer_settings_id").unwrap_or("External printer").to_string()],
                Kind::Process => vec![c.string("print_settings_id").unwrap_or("External process").to_string()],
                Kind::Filament => names.clone(),
            };
            for (i, name) in ids.iter().enumerate() {
                let builtin = kind == Kind::Filament && name == DEFAULT_FILAMENT;
                if builtin {
                    coll.insert_default_filament();
                }
                let mut p = coll.find(name).cloned().unwrap_or_else(|| Preset {
                    name: name.clone(),
                    alias: name.clone(),
                    kind,
                    vendor: None,
                    renamed_from: vec![],
                    filament_id: String::new(),
                    setting_id: String::new(),
                    description: String::new(),
                    version: String::new(),
                    config: kind.defaults(),
                    excluded_from: BTreeSet::new(),
                });
                for k in kind.keys() {
                    if let Some(opt) = c.get(k) {
                        if kind == Kind::Filament
                            && opt.is_vector()
                            && ids.len() > 1
                            && !matches!(k, "compatible_printers" | "compatible_prints")
                            && !opt.is_empty()
                        {
                            let mut v = opt.clone();
                            if let Some((start, len)) = slot_range(c, coll, &names, k, i, opt.len().unwrap_or_default())
                            {
                                v.set_range(opt, start, len)?;
                            } else {
                                v.resize(1, None)?;
                                v.set_at(opt, 0, i)?;
                            }
                            p.config.insert(k, v);
                        } else {
                            p.config.insert(k, opt.clone())
                        }
                    }
                }
                if kind == Kind::Process
                    && let Some(printers) = c.strings("print_compatible_printers")
                {
                    p.config.insert("compatible_printers", Value::Strings(printers.to_vec()));
                }
                if kind != Kind::Machine
                    && let Some(expr) = c
                        .strings("compatible_machine_expression_group")
                        .and_then(|v| v.get(if kind == Kind::Process { 0 } else { i + 1 }))
                {
                    p.config.insert("compatible_printers_condition", Value::String(expr.clone()));
                }
                if kind == Kind::Filament
                    && let Some(expr) = c.strings("compatible_process_expression_group").and_then(|v| v.get(i))
                {
                    p.config.insert("compatible_prints_condition", Value::String(expr.clone()));
                }
                if let Some(s) = c.strings("inherits_group").and_then(|v| {
                    v.get(match kind {
                        Kind::Process => 0,
                        Kind::Filament => i + 1,
                        Kind::Machine => names.len() + 1,
                    })
                }) {
                    p.config.insert("inherits", Value::String(s.clone()));
                }
                if kind == Kind::Filament
                    && let Some(id) = c.strings("filament_ids").and_then(|v| v.get(i))
                {
                    p.filament_id = id.clone();
                }
                if i == 0 {
                    coll.edited = Some(p.clone())
                }
                if !builtin {
                    coll.presets.entry(name.clone()).or_insert(p);
                }
            }
        }
        self.extruder_ams_count = c.strings("extruder_ams_count").unwrap_or_default().to_vec();
        self.filament_names = names;
        self.project_config.apply_only(c, PROJECT.iter().copied().filter(|k| c.has(k)), true)?;
        Ok(())
    }
}

impl Default for PresetBundle {
    fn default() -> Self {
        let mut project_config = DynamicConfig::default();
        for &key in PROJECT {
            project_config.get_or_create(key);
        }
        Self {
            project_config,
            printers: PresetCollection::default(),
            physical_printers: PhysicalPrinters::default(),
            filaments: PresetCollection::default(),
            prints: PresetCollection::default(),
            vendors: BTreeMap::new(),
            warnings: vec![],
            failed_vendors: BTreeMap::new(),
            filament_names: vec![],
            extruder_ams_count: vec![],
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_includes_ui_options() {
        let b = PresetBundle::default();
        assert_eq!(b.project_config.strings("filament_colour_type").unwrap(), ["1"]);
        assert_eq!(b.project_config.strings("filament_multi_colour").unwrap(), [""]);
        for k in ["has_filament_switcher", "enable_filament_dynamic_map"] {
            assert_eq!(b.project_config.bool(k), Some(false));
        }
    }
    #[test]
    fn remove_middle_filament_and_add_nozzle() {
        let mut b = PresetBundle { filament_names: vec!["A".into(), "C".into()], ..Default::default() };
        b.project_config.insert("flush_volumes_matrix", Value::Floats(vec![0., 1., 2., 3., 0., 4., 5., 6., 0.]));
        b.project_config.insert("flush_volumes_vector", Value::Floats(vec![20., 30., 40., 50.]));
        b.resize_flush(2, Some(1));
        assert_eq!(b.project_config.floats("flush_volumes_matrix").unwrap(), [0., 2., 5., 0., 0., 70., 70., 0.]);
    }
}

#[cfg(test)]
#[test]
fn x2d_paired_limits_use_the_already_reduced_variant_table() -> Result<()> {
    // Seed 1741, case 449. The second tool's original column is gone by the paired pass.
    let mut b = PresetBundle::default();
    let mut c = DynamicConfig::default();
    c.load_json(
        br#"{
 "printer_extruder_variant":["Direct Drive Standard","Direct Drive High Flow","Bowden Standard","Bowden High Flow"],
 "printer_extruder_id":["1","1","2","2"],"extruder_type":["Direct Drive","Bowden"],
 "extruder_variant_list":["Direct Drive Standard,Direct Drive High Flow","Bowden Standard,Bowden High Flow"],
 "machine_max_speed_e":["30","30","30","30","120","120","120","120"],"nozzle_diameter":["0.8","0.8"]
 }"#,
        &mut SubstitutionContext::new(orca_config::SubstitutionRule::Enable),
        true,
    )?;
    b.load_config(&c)?;
    assert_eq!(b.full_config(true)?.floats("machine_max_speed_e").unwrap(), [30.; 4]);
    Ok(())
}

#[test]
fn drying_lengths_include_single_values_and_alias_exclusions_follow_merge() -> Result<()> {
    let mut b = PresetBundle::default();
    let mut c = DynamicConfig::default();
    c.insert("filament_settings_id", Value::Strings(vec!["Generic HIPS @System".into(), "Generic HIPS @X2D".into()]));
    c.insert("printer_settings_id", Value::String("Bambu Lab X2D 0.6 nozzle".into()));
    b.load_config(&c)?;
    let counts = b.full_config_secure()?;
    assert!(
        counts.strings("filament_dev_value_count").unwrap().iter().any(|s| s == "filament_dev_ams_drying_time:1,1")
    );
    let printer = b.printers.selected()?;
    for p in b.filaments.presets.values_mut() {
        p.alias = "Generic HIPS".into();
        if p.name.ends_with("@System") {
            p.vendor = Some(LIBRARY.into());
        } else {
            p.vendor = Some("BBL".into());
            p.config.insert("compatible_printers", Value::Strings(vec![printer.name.clone()]));
        }
    }
    assert!(b.filaments.presets["Generic HIPS @System"].compatible_with(printer));
    b.update_system_maps();
    assert!(!b.filaments.presets["Generic HIPS @System"].compatible_with(b.printers.selected()?));
    Ok(())
}

#[test]
fn project_columns_and_conditions() -> Result<()> {
    let mut b = PresetBundle::default();
    let mut c = DynamicConfig::default();
    c.load_json(
        br#"{
 "filament_settings_id":["Blue","Green"],"filament_self_index":["1","1","2"],
 "filament_extruder_variant":["Direct Drive Standard","Bowden Standard","Direct Drive Standard"],
 "filament_dev_value_count":["filament_dev_ams_drying_time:2,1"],
 "filament_dev_ams_drying_time":["1","2","3"],
 "compatible_machine_expression_group":["num_extruders == 2","",""],
 "compatible_process_expression_group":["","wall_loops > 2"]
 }"#,
        &mut SubstitutionContext::new(orca_config::SubstitutionRule::Enable),
        true,
    )?;
    b.load_config(&c)?;
    assert_eq!(b.filaments.presets["Blue"].config.strings("filament_extruder_variant").unwrap().len(), 2);
    assert_eq!(b.filaments.presets["Green"].config.get("filament_dev_ams_drying_time").unwrap().serialize()?, "3");
    assert_eq!(b.filaments.presets["Green"].config.string("compatible_prints_condition"), Some("wall_loops > 2"));
    let joined = b.full_config_secure()?;
    assert_eq!(joined.get("filament_dev_ams_drying_time").unwrap().serialize()?, "1,2,3");
    Ok(())
}

#[test]
fn preset_selection_uses_hidden_default_if_no_installed_filament_fits() -> Result<()> {
    let mut bundle = PresetBundle::default();
    let mut config = DynamicConfig::full_print_config();
    config.insert("printer_settings_id", Value::String("Printer".into()));
    config.insert("print_settings_id", Value::String("User process".into()));
    config.insert("filament_settings_id", Value::Strings(vec!["Installed PLA".into()]));
    bundle.load_config(&config)?;
    let mut alternative = bundle.filaments.selected()?.clone();
    alternative.name = "Uninstalled PLA".into();
    alternative.vendor = Some("System".into());
    bundle.filaments.presets.insert(alternative.name.clone(), alternative);
    bundle
        .filaments
        .presets
        .get_mut("Installed PLA")
        .unwrap()
        .config
        .insert("compatible_prints", Value::Strings(vec!["System process".into()]));
    bundle.filaments.select("Installed PLA", true)?;

    bundle.update_compatible_filaments(|p| p.name == "Installed PLA")?;
    assert_eq!(bundle.filament_names, [DEFAULT_FILAMENT]);
    let default = bundle.filaments.selected()?;
    assert!(default.vendor.is_none());
    assert!(default.config.diff(&Kind::Filament.defaults()).is_empty());
    assert!(bundle.filaments.ordered().all(|p| p.name != DEFAULT_FILAMENT));
    let saved = bundle.full_config_secure()?;
    bundle.load_config(&saved)?;
    assert!(bundle.filaments.ordered().all(|p| p.name != DEFAULT_FILAMENT));

    bundle.update_compatible_filaments(|_| true)?;
    assert_eq!(bundle.filament_names, ["Uninstalled PLA"]);
    bundle.update_compatible_filaments(|p| p.name == "Installed PLA")?;
    assert_eq!(bundle.filament_names, ["Uninstalled PLA"], "a selected filament stays while it fits");
    bundle.filament_names.push("Uninstalled PLA".into());
    bundle.update_compatible_filaments(|p| p.name == "Installed PLA")?;
    assert_eq!(bundle.filament_names, ["Uninstalled PLA"; 2]);
    Ok(())
}
