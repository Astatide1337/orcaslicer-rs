//! Merges printer, process and filaments with the options of the command line into the settings of a project.

use crate::presets::Loaded;
use crate::report::{
    CONFIG_FILE_ERROR, INVALID_PRINTER_TECH, INVALID_VALUES, MIXED_FILAMENT_INVALID, PROCESS_NOT_COMPATIBLE, Result,
};
use crate::run::Run;
use orca_config::enums::{BedType, ConfigEnum, ExtruderType, NozzleVolumeType, PrinterTechnology};
use orca_config::escape::{escape_strings, unescape_strings};
use orca_config::flush::{FLUSH_VOLUME_TO_SUPPORT, FlushVolumes, MIN_FLUSH_VOLUME_FROM_SUPPORT, parse_color4};
use orca_config::keys::{FILAMENT_DEV_OPTIONS, FILAMENT_OPTIONS_WITH_VARIANT};
use orca_config::option::get_at;
use orca_config::variants::{MACHINE, get_extruder_variant_string, normalize_filament_values};
use orca_config::{ConfigError, ConfigOption, DynamicConfig, Value};
use orca_presets::{Kind, Preset, PresetBundle};
use std::path::Path;

fn invalid(e: impl std::fmt::Display) -> i32 {
    eprintln!("{e}");
    CONFIG_FILE_ERROR
}

/// An option of a type that never fails to be created because the settings define it.
fn option<'a>(config: &'a mut DynamicConfig, key: &str) -> &'a mut ConfigOption {
    config.get_or_create(key).unwrap_or_else(|| panic!("{key} is an option"))
}
fn strings<'a>(config: &'a mut DynamicConfig, key: &str) -> &'a mut Vec<String> {
    match &mut option(config, key).value {
        Value::Strings(v) => v,
        _ => panic!("{key} is a list of texts"),
    }
}
fn ints<'a>(config: &'a mut DynamicConfig, key: &str) -> &'a mut Vec<i32> {
    match &mut option(config, key).value {
        Value::Ints(v) => v,
        _ => panic!("{key} is a list of integers"),
    }
}
fn floats<'a>(config: &'a mut DynamicConfig, key: &str) -> &'a mut Vec<f64> {
    match &mut option(config, key).value {
        Value::Floats(v) => v,
        _ => panic!("{key} is a list of numbers"),
    }
}

/// The files named by `--load-settings` and `--load-filaments`.
#[derive(Debug, Default)]
pub struct Files {
    machine: Option<Loaded>,
    process: Option<Loaded>,
    /// With the number of the slot from 1 up. A slot whose name is empty has none.
    filaments: Vec<(usize, Loaded)>,
    filament_count: usize,
}

/// Only printers that melt filament are supported.
fn check_technology(run: &Run, loaded: Option<&DynamicConfig>) -> Result<()> {
    let of = |c: &DynamicConfig| c.enumeration::<PrinterTechnology>("printer_technology");
    let typed = of(&run.given).unwrap_or(PrinterTechnology::Fff);
    let wrong = match loaded {
        Some(config) => of(config).is_some_and(|t| t != typed),
        None => typed != PrinterTechnology::Fff,
    };
    if wrong {
        eprintln!("invalid printer_technology");
        return Err(INVALID_PRINTER_TECH.into());
    }
    Ok(())
}

pub fn load_files(run: &mut Run) -> Result<Files> {
    let mut files = Files::default();
    for file in run.list("load_settings") {
        let mut loaded = run.presets.load(&file, &mut run.report)?;
        check_technology(run, Some(&loaded.config))?;
        let (slot, id, kind) = match loaded.kind {
            Kind::Machine => (&mut files.machine, "printer_settings_id", "machine"),
            Kind::Process => (&mut files.process, "print_settings_id", "process"),
            Kind::Filament => continue,
        };
        if slot.as_ref().is_some_and(|s| !s.name.is_empty()) {
            eprintln!("duplicate {kind} config file: {file}");
            return Err(CONFIG_FILE_ERROR.into());
        }
        loaded.config.set(id, Value::String(loaded.name.clone())).map_err(invalid)?;
        *slot = Some(loaded);
    }
    let names = run.list("load_filaments");
    files.filament_count = names.len();
    let mut default = None;
    if run.flag("load_defaultfila") && !names.is_empty() {
        let first = names.iter().find(|n| !n.is_empty()).ok_or(CONFIG_FILE_ERROR)?;
        default = Some(load_filament(run, first)?);
    }
    for (index, name) in names.iter().enumerate() {
        let loaded = if name.is_empty() { default.clone() } else { Some(load_filament(run, name)?) };
        files.filaments.extend(loaded.map(|l| (index + 1, l)));
    }
    Ok(files)
}

fn load_filament(run: &mut Run, file: &str) -> Result<Loaded> {
    let loaded = run.presets.load(file, &mut run.report)?;
    if loaded.kind != Kind::Filament {
        eprintln!("run: unknown config type {} of file {file} in load-filaments", loaded.kind.name());
        return Err(CONFIG_FILE_ERROR.into());
    }
    check_technology(run, Some(&loaded.config))?;
    Ok(loaded)
}

/// The name that the lists of compatible printers use.
fn system_name(loaded: &Loaded) -> &str {
    if loaded.is_system { &loaded.name } else { loaded.inherits() }
}

fn check_compatible(files: &Files) -> Result<()> {
    let preset = |name: &str, kind, config: &DynamicConfig| Preset {
        name: name.into(),
        kind,
        vendor: None,
        alias: String::new(),
        renamed_from: vec![],
        filament_id: String::new(),
        setting_id: String::new(),
        description: String::new(),
        config: config.clone(),
        excluded_from: Default::default(),
    };
    let named = |l: &Option<Loaded>| l.as_ref().is_some_and(|l| !l.name.is_empty());
    let compatible = match (&files.process, &files.machine) {
        (Some(process), machine) if named(&files.process) => {
            let machine = match machine {
                Some(m) if !m.name.is_empty() => preset(system_name(m), Kind::Machine, &m.config),
                _ => preset("", Kind::Machine, &DynamicConfig::default()),
            };
            preset("__compat_check", Kind::Process, &process.config).compatible_with(&machine)
        }
        _ => true,
    };
    if compatible { Ok(()) } else { Err(PROCESS_NOT_COMPATIBLE.into()) }
}

/// Kept in files but no settings of a project.
const NOT_MERGED: &[&str] = &[
    "compatible_prints",
    "compatible_printers",
    "model_id",
    "inherits",
    "dev_model_name",
    "name",
    "from",
    "type",
    "version",
    "setting_id",
    "instantiation",
];

/// `update_full_config`
fn take(into: &mut DynamicConfig, from: &DynamicConfig) -> Result<()> {
    for (key, value) in from.iter().filter(|(k, _)| !NOT_MERGED.contains(k)) {
        option(into, key).set(value).map_err(invalid)?;
    }
    Ok(())
}

const PRINTER_GCODES: &[&str] = &[
    "change_filament_gcode",
    "layer_change_gcode",
    "machine_end_gcode",
    "machine_pause_gcode",
    "machine_start_gcode",
    "template_custom_gcode",
    "printing_by_object_gcode",
    "before_layer_change_gcode",
    "time_lapse_gcode",
    "wrapping_detection_gcode",
];

/// `load_default_gcodes_to_config`: scripts that a preset leaves out are empty.
fn add_empty_gcodes(config: &mut DynamicConfig, kind: Kind) {
    if config.is_empty() {
        return;
    }
    match kind {
        Kind::Machine => PRINTER_GCODES.iter().for_each(|k| _ = option(config, k)),
        Kind::Filament => {
            for key in ["filament_start_gcode", "filament_end_gcode"] {
                let texts = strings(config, key);
                if texts.is_empty() {
                    texts.push(String::new());
                }
            }
        }
        Kind::Process => {}
    }
}

/// The speeds and accelerations that a printer allows at most when nobody watches it.
fn apply_safe_limits(resources: &Path, model: &str, config: &mut DynamicConfig) {
    let limits = || {
        let text = std::fs::read(resources.join("profiles/BBL/cli_config.json")).ok()?;
        let root: serde_json::Value = serde_json::from_slice(&text).ok()?;
        let limits = root.get("printer")?.get(model)?.get("machine_limits")?.as_object()?.clone();
        limits.into_iter().map(|(k, v)| Some((k, v.as_str()?.to_string()))).collect::<Option<Vec<_>>>()
    };
    for (key, text) in limits().unwrap_or_default() {
        let key = format!("machine_max{}", key.get(8..).unwrap_or_default());
        let Some(Value::Floats(values)) = config.get_mut(&key).map(|o| &mut o.value) else { continue };
        let mut limit = ConfigOption::from(Value::Floats(vec![]));
        if !limit.deserialize(&text, false).unwrap_or(false) {
            return;
        }
        let Value::Floats(limit) = limit.value else { return };
        for (value, limit) in values.iter_mut().zip(limit) {
            if limit != 0. && limit < *value {
                *value = limit;
            }
        }
    }
}

/// `Preset::get_default_bed_type`
fn default_bed_type(config: &DynamicConfig, installed: &PresetBundle) -> BedType {
    let name = config.string("default_bed_type").unwrap_or_default();
    if name.is_empty() {
        let model = config.string("printer_model").unwrap_or_default();
        let mut models = installed.vendors.values().flat_map(|v| v.models.values());
        let id = models.find(|m| m.name == model).map_or("", |m| &m.model_id);
        return if matches!(id, "BL-P001" | "BL-P002" | "C13") { BedType::Pc } else { BedType::Pei };
    }
    let number = || {
        let digits: String = name.trim_start().chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    let known = BedType::MAP.value(name).filter(|v| *v > 0).or_else(number);
    known.filter(|v| *v > 0).and_then(BedType::from_i32).unwrap_or(BedType::Pei)
}

/// One value per nozzle. A nozzle that the list leaves out takes the first.
fn per_nozzle<E: ConfigEnum>(config: &DynamicConfig, keys: &[&str], nozzles: usize, default: E) -> Vec<E> {
    let list = keys.iter().find_map(|k| config.enums(k).filter(|v| !v.is_empty()));
    let value = |i| list.and_then(|v| E::from_i32(*get_at(v, i))).unwrap_or(default);
    (0..nozzles).map(value).collect()
}

/// Whether a printer, a process and filaments leave `key` to one of them.
fn columns_of(key: &str, count: usize) -> Vec<usize> {
    let owned = |kind: Kind| kind.keys().any(|k| k == key);
    let mut columns = vec![];
    if owned(Kind::Process) {
        columns.push(0);
    }
    if owned(Kind::Filament) {
        columns.extend(1..count.saturating_sub(1));
    }
    if owned(Kind::Machine) {
        columns.push(count - 1);
    }
    columns
}

/// Whether both have the same values for every filament. A missing one counts as the first.
fn same_value(a: &ConfigOption, b: &ConfigOption) -> bool {
    if !a.is_vector() || !b.is_vector() {
        return a.is_vector() == b.is_vector() && a.serialize().ok() == b.serialize().ok();
    }
    let (a, b) = (a.serialize_items().unwrap_or_default(), b.serialize_items().unwrap_or_default());
    if a.is_empty() || b.is_empty() {
        return a.is_empty() && b.is_empty();
    }
    (0..a.len().max(b.len())).all(|i| get_at(&a, i) == get_at(&b, i))
}

/// Everything that slicing needs to know about the printer besides its settings.
#[derive(Debug)]
pub struct Project {
    pub config: DynamicConfig,
    pub printer_name: String,
    pub filament_count: usize,
    pub nozzles: usize,
}

pub fn merge(run: &mut Run, files: Files) -> Result<Project> {
    check_compatible(&files)?;
    let count = files.filament_count;
    let mut config = DynamicConfig::default();
    strings(&mut config, "different_settings_to_system").resize(count + 2, String::new());
    strings(&mut config, "inherits_group").resize(count + 2, String::new());
    let given = files.process.as_ref().and_then(|p| p.config.strings("different_settings_to_system"));
    if let Some(different) = given.and_then(<[String]>::first).cloned() {
        strings(&mut config, "different_settings_to_system")[0] = different;
    }

    let mut printer_name = String::new();
    if let Some(mut machine) = files.machine.filter(|m| !m.name.is_empty()) {
        if !machine.is_system {
            strings(&mut config, "inherits_group")[count + 1] = machine.inherits().into();
        }
        strings(&mut config, "different_settings_to_system")[count + 1] = run.presets.different_settings(&machine);
        add_empty_gcodes(&mut machine.config, Kind::Machine);
        take(&mut config, &machine.config)?;
        let model = machine.config.string("printer_model").unwrap_or_default();
        apply_safe_limits(&run.resources, model, &mut config);
        if !run.given.has("curr_bed_type")
            && let Ok(installed) = run.presets.installed()
        {
            let preset = installed.printers.find_parent(&machine.name).map_or(&machine.config, |p| &p.config);
            let bed = default_bed_type(preset, installed).to_i32();
            config.set("curr_bed_type", Value::Enum(bed)).map_err(invalid)?;
        }
        printer_name = machine.name;
    }
    let nozzles = config.floats("nozzle_diameter").map_or(1, <[f64]>::len);

    strings(&mut config, "print_compatible_printers");
    if let Some(process) = files.process.filter(|p| !p.name.is_empty()) {
        if !process.is_system {
            strings(&mut config, "inherits_group")[0] = process.inherits().into();
        }
        if strings(&mut config, "different_settings_to_system")[0].is_empty() {
            strings(&mut config, "different_settings_to_system")[0] = run.presets.different_settings(&process);
        }
        let printers = process.config.strings("compatible_printers").unwrap_or_default().to_vec();
        *strings(&mut config, "print_compatible_printers") = printers;
        take(&mut config, &process.config)?;
    }
    for key in ["printer_extruder_variant", "print_extruder_variant"] {
        option(&mut config, key);
    }
    // A preset may bring shorter lists.
    for key in ["different_settings_to_system", "inherits_group"] {
        let texts = strings(&mut config, key);
        texts.resize(texts.len().max(count + 2), String::new());
    }

    let typed = run.extra.enums("nozzle_volume_type").is_some_and(|v| !v.is_empty());
    let source = if typed { &run.extra } else { &config };
    let keys = ["nozzle_volume_type", "default_nozzle_volume_type"];
    let volumes: Vec<NozzleVolumeType> = per_nozzle(source, &keys, nozzles, NozzleVolumeType::Standard);
    let numbers = Value::Enums(volumes.iter().map(|v| v.to_i32()).collect());
    if run.extra.has("nozzle_volume_type") {
        run.extra.set("nozzle_volume_type", numbers.clone()).map_err(invalid)?;
    }
    config.set("nozzle_volume_type", numbers).map_err(invalid)?;
    let drives = per_nozzle(&config, &["extruder_type"], nozzles, ExtruderType::DirectDrive);

    if count > 0 {
        merge_filaments(run, &mut config, files.filaments, count)?;
    }
    flush_volumes(run, &mut config, count, &drives, &volumes)?;
    override_settings(run, &mut config)?;
    config.normalize_fdm(0);

    let mixed = config.bools("filament_is_mixed").unwrap_or_default();
    if mixed.iter().skip(count).any(|m| *m != 0) {
        return Err(MIXED_FILAMENT_INVALID.into());
    }
    if count > 0 {
        config.resize_mixed_filament_metadata(count, count);
    }
    check_technology(run, None)?;
    config.set("printer_technology", Value::Enum(PrinterTechnology::Fff.to_i32())).map_err(invalid)?;
    for (key, value) in DynamicConfig::full_print_config().iter() {
        if !config.has(key) {
            config.insert(key, value.clone());
        }
    }
    if count > 0 {
        config.ensure_filament_variant_columns(count);
    }
    normalize_filament_values(&mut config).map_err(invalid)?;
    let errors = config.validate(true);
    if !errors.is_empty() {
        eprintln!("Param values in 3mf/config error: ");
        errors.iter().for_each(|(key, error)| eprintln!("{key}: {error}"));
        return Err(INVALID_VALUES.into());
    }
    Ok(Project { config, printer_name, filament_count: count, nozzles })
}

/// Which values belong to a filament: where they start and how many there are.
fn slots(config: &mut DynamicConfig, count: usize) -> (Vec<usize>, Vec<usize>) {
    let n = count as i32;
    let valid = config
        .ints("filament_self_index")
        .is_some_and(|v| v.len() >= count && v.iter().max() == Some(&n) && v.iter().all(|i| *i >= 1));
    if !valid {
        *ints(config, "filament_self_index") = (1..=n).collect();
    }
    let (mut starts, mut sizes) = (vec![0; count], vec![1; count]);
    let (mut slot, mut current) = (0, 0);
    for (i, &filament) in config.ints("filament_self_index").unwrap_or_default().iter().enumerate() {
        if filament > current {
            current = filament;
            starts[slot] = i;
            slot += 1;
        } else {
            sizes[slot - 1] += 1;
        }
    }
    (starts, sizes)
}

fn set_text(config: &mut DynamicConfig, key: &str, count: usize, slot: usize, text: &str) {
    let texts = strings(config, key);
    if texts.len() < count {
        let first = texts.first().map_or(text, String::as_str).to_string();
        texts.resize(count, first);
    }
    texts[slot] = text.into();
}

fn merge_filaments(
    run: &Run,
    config: &mut DynamicConfig,
    mut filaments: Vec<(usize, Loaded)>,
    count: usize,
) -> Result<()> {
    let (mut starts, old_sizes) = slots(config, count);
    let mut new_sizes = old_sizes.clone();
    let variant = "filament_extruder_variant";
    let standard = get_extruder_variant_string(ExtruderType::DirectDrive, NozzleVolumeType::Standard);
    for (_, loaded) in &filaments {
        for key in FILAMENT_OPTIONS_WITH_VARIANT.iter().filter(|k| **k != variant && loaded.config.has(k)) {
            option(config, key);
        }
    }
    normalize_filament_values(config).map_err(invalid)?;
    for (index, (slot, loaded)) in filaments.iter_mut().enumerate() {
        let filament = *slot - 1;
        let applied = |key: &str, result: std::result::Result<(), ConfigError>| {
            result.map_err(|e| {
                eprintln!("filament {}: option {key} could not be applied: {e}", filament + 1);
                CONFIG_FILE_ERROR
            })
        };
        let different = run.presets.different_settings(loaded);
        add_empty_gcodes(&mut loaded.config, Kind::Filament);
        set_text(config, "filament_settings_id", count, filament, &loaded.name);
        loaded.config.remove("filament_settings_id");
        strings(config, "different_settings_to_system")[filament + 1] = different;
        let parent = if loaded.is_system { "" } else { loaded.inherits() };
        strings(config, "inherits_group")[filament + 1] = parent.into();
        set_text(config, "filament_ids", count, filament, &loaded.filament_id);

        if !config.has(variant) {
            *strings(config, variant) = vec![standard.clone(); count];
        }
        let current = strings(config, variant);
        if current.len() < count {
            current.resize(count, standard.clone());
        }
        let current = current.clone();
        let new = strings(&mut loaded.config, variant).clone();
        let (start, old_size) = (starts[filament], old_sizes[filament]);
        let old: Vec<i32> = new
            .iter()
            .map(|v| (start..(start + old_size).min(current.len())).find(|&j| current[j] == *v))
            .map(|j| j.map_or(-1, |j| j as i32))
            .collect();

        for (key, source) in loaded.config.iter() {
            if !source.is_vector() {
                let (group, size, at) = match key {
                    "compatible_printers_condition" => ("compatible_machine_expression_group", count + 2, filament + 1),
                    "compatible_prints_condition" => ("compatible_process_expression_group", count, filament),
                    _ => continue,
                };
                let group = option(config, group);
                if group.is_empty() {
                    group.value = Value::Strings(vec![String::new(); size]);
                }
                group.set_at(source, at, 0).map_err(invalid)?;
                continue;
            }
            let skipped =
                ["compatible_prints", "compatible_printers", "model_id", "dev_model_name", "filament_settings_id"];
            if skipped.contains(&key) || FILAMENT_DEV_OPTIONS.contains(&key) {
                continue;
            }
            let target = option(config, key);
            if !FILAMENT_OPTIONS_WITH_VARIANT.contains(&key) {
                target.set_at(source, filament, 0).map_err(invalid)?;
                continue;
            }
            let mut source = source.clone();
            if !source.is_empty() && target.len().unwrap_or(0) < start + old_size {
                applied(key, target.resize(start + old_size, Some(&source)))?;
            }
            let none = vec![-1; new.len()];
            applied(key, target.set_with_restore_2(&mut source, &none, start, old_size, true))?;
            if key == variant {
                new_sizes[filament] = new.len();
            }
        }
        // What the filament does not set keeps its values, and a new variant takes those of the first.
        let kept: Vec<i32> = old.iter().map(|i| if *i < 0 { start as i32 } else { *i }).collect();
        for key in FILAMENT_OPTIONS_WITH_VARIANT.iter().filter(|k| !loaded.config.has(k)) {
            if let Some(target) = config.get_mut(key).filter(|t| t.len().is_some_and(|n| n >= start + old_size)) {
                let mut values = target.clone();
                applied(key, target.set_with_restore_2(&mut values, &kept, start, old_size, true))?;
            }
        }
        for later in starts.iter_mut().skip(index + 1) {
            *later = (*later + new.len()).saturating_sub(old_size);
        }
    }

    if (1..=count).all(|slot| filaments.iter().any(|f| f.0 == slot)) {
        let configs: Vec<_> = filaments.iter().map(|f| &f.1.config).collect();
        config.set_filament_dev_options(&configs, &[]).map_err(invalid)?;
    }
    if let Some(size) = config.strings(variant).map(<[String]>::len) {
        let owners = (1..).zip(&new_sizes).flat_map(|(i, n)| std::iter::repeat_n(i, *n));
        *ints(config, "filament_self_index") = owners.chain(std::iter::repeat(1)).take(size).collect();
    }
    Ok(())
}

/// Colours of the filaments and the volumes to purge between them.
fn flush_volumes(
    run: &mut Run,
    config: &mut DynamicConfig,
    count: usize,
    drives: &[ExtruderType],
    volumes: &[NozzleVolumeType],
) -> Result<()> {
    let nozzles = volumes.len();
    let grown = count > 0 && config.strings("filament_colour").is_none_or(|c| c.len() < count);
    if grown {
        strings(config, "filament_colour").resize(count, "#FFFFFF".into());
    }
    let typed = run.extra.has("filament_colour");
    let standard = volumes.iter().all(|v| *v == NozzleVolumeType::Standard);
    let changed = grown || typed || !config.has("flush_volumes_matrix") || nozzles != 1 || !standard;
    if !config.has("filament_colour") || !changed {
        return Ok(());
    }
    if let Some(Value::Strings(colours)) = run.extra.remove("filament_colour").map(|o| o.value) {
        for (old, new) in strings(config, "filament_colour").iter_mut().zip(colours) {
            if !new.is_empty() {
                *old = new;
            }
        }
    }
    let colours: Vec<_> = strings(config, "filament_colour").iter().map(|c| parse_color4(c)).collect();
    let count = colours.len();
    if count == 0 {
        return Ok(());
    }
    let diameters = option(config, "filament_diameter");
    if diameters.len().unwrap_or(0) < count {
        diameters.resize(count, None).map_err(invalid)?;
    }
    let Value::Bools(support) = &mut option(config, "filament_is_support").value else {
        unreachable!("a list of switches")
    };
    if support.len() < count {
        support.resize(count, 0);
    }
    let support = support.clone();
    let residues = config.min_flush_volumes(0);
    if support.len() != count {
        return Err(CONFIG_FILE_ERROR.into());
    }
    floats(config, "flush_multiplier").resize(nozzles, 1.);
    let mut datasets = ints(config, "nozzle_flush_dataset").clone();
    datasets.resize(config.strings(MACHINE.variant).map_or(1, |v| v.len().max(1)), 0);
    let mixed = run.extra.bools("filament_is_mixed").or_else(|| config.bools("filament_is_mixed"));
    let mixed: Vec<bool> = (0..count).map(|i| mixed.and_then(|m| m.get(i)).is_some_and(|m| *m != 0)).collect();
    let mut matrix = vec![];
    for (nozzle, (drive, volume)) in drives.iter().zip(volumes).enumerate() {
        let listed = config.has(MACHINE.id) && config.has(MACHINE.variant);
        let index = listed.then(|| config.get_index_for_extruder(nozzle as i32 + 1, MACHINE, *drive, *volume, 1));
        let dataset = datasets[index.flatten().filter(|i| *i < datasets.len()).unwrap_or(0)];
        let volumes = FlushVolumes::new(&run.resources, dataset);
        for (from, to) in (0..count).flat_map(|from| (0..count).map(move |to| (from, to))) {
            matrix.push(if from == to || mixed[from] || mixed[to] {
                0.
            } else if support[to] != 0 {
                f64::from(FLUSH_VOLUME_TO_SUPPORT)
            } else {
                let volume = volumes.volume(colours[from], colours[to], residues[from]);
                f64::from(if support[from] != 0 { volume.max(MIN_FLUSH_VOLUME_FROM_SUPPORT) } else { volume })
            });
        }
    }
    *floats(config, "flush_volumes_matrix") = matrix;
    Ok(())
}

/// Puts the options of the command line over the presets and records which of them make a difference.
fn override_settings(run: &Run, config: &mut DynamicConfig) -> Result<()> {
    let typed: Vec<&str> = run.given.keys().filter(|k| run.extra.has(k)).collect();
    let before: Vec<_> = typed.into_iter().map(|key| (key, config.get(key).cloned())).collect();
    config.apply(&run.extra, true).map_err(invalid)?;
    for (key, old) in before {
        if old.is_some_and(|old| config.get(key).is_some_and(|new| same_value(&old, new))) {
            continue;
        }
        let columns = strings(config, "different_settings_to_system");
        for column in columns_of(key, columns.len()) {
            let mut keys = vec![];
            unescape_strings(&columns[column], &mut keys);
            if !keys.iter().any(|k| k == key) {
                keys.push(key.into());
                columns[column] = escape_strings(&keys);
            }
        }
    }
    Ok(())
}
