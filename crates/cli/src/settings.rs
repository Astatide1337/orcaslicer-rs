//! Merges printer, process and filaments with the options of the command line into the settings of a project.

use crate::presets::Loaded;
use crate::project::{Source, is_smooth_timelapse, kept_keys};
use crate::report::{
    CONFIG_FILE_ERROR, INVALID_PARAMS, INVALID_PRINTER_TECH, INVALID_VALUES, MIXED_FILAMENT_INVALID,
    NEW_MACHINE_NOT_SUPPORTED, PROCESS_NOT_COMPATIBLE, Result,
};
use crate::run::Run;
use orca_config::enums::{ConfigEnum, ExtruderType, NozzleVolumeType, PrinterTechnology};
use orca_config::escape::{escape_strings, unescape_strings};
use orca_config::flush::{FLUSH_VOLUME_TO_SUPPORT, FlushVolumes, MIN_FLUSH_VOLUME_FROM_SUPPORT, parse_color4};
use orca_config::keys::{FILAMENT_DEV_OPTIONS, FILAMENT_OPTIONS_WITH_VARIANT};
use orca_config::option::get_at;
use orca_config::variants::{MACHINE, PROCESS, get_extruder_variant_string, normalize_filament_values};
use orca_config::{ConfigError, ConfigOption, DynamicConfig, Value};
use orca_presets::{Kind, Preset};
use orca_project::{EmbeddedPreset, PresetKind};
use std::collections::BTreeSet;
use std::path::Path;

pub fn invalid(e: impl std::fmt::Display) -> i32 {
    eprintln!("{e}");
    CONFIG_FILE_ERROR
}

/// An option of a type that never fails to be created because the settings define it.
pub fn option<'a>(config: &'a mut DynamicConfig, key: &str) -> &'a mut ConfigOption {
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
    filaments: Vec<Slot>,
    filament_count: usize,
    /// The process that the printer recommends.
    default_process: String,
    /// `--uptodate`: what the presets of the project are now.
    current_machine: Option<Loaded>,
    current_process: Option<Loaded>,
}

/// A filament and its number from 1 up. A slot whose name is empty has none.
#[derive(Debug)]
struct Slot {
    number: usize,
    loaded: Loaded,
    /// The project names the filament, and its vendor may have changed it since.
    refreshed: bool,
}

/// Only printers that melt filament are supported.
pub fn check_technology(run: &Run, loaded: Option<&DynamicConfig>) -> Result<()> {
    let of = |c: &DynamicConfig| c.enumeration::<PrinterTechnology>("printer_technology");
    let typed = of(&run.given).unwrap_or(PrinterTechnology::Fff);
    let wrong = match loaded {
        Some(config) => of(config).is_some_and(|t| t != typed),
        None => typed != PrinterTechnology::Fff,
    };
    if wrong {
        eprintln!("invalid printer_technology ");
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
        files.filaments.extend(loaded.map(|loaded| Slot { number: index + 1, loaded, refreshed: false }));
    }
    Ok(files)
}

/// `--uptodate`: loads the present state of the presets that a project names from the given files. The original also
/// looks for full presets of Bambu Lab in its resources, but no release has them.
pub fn load_current(run: &mut Run, files: &mut Files, source: &mut Source) -> Result<()> {
    if !source.native || !run.flag("uptodate") {
        return Ok(());
    }
    for file in run.list("uptodate_settings") {
        let mut loaded = run.presets.load(&file, &mut run.report)?;
        let (named, given, id) = match loaded.kind {
            Kind::Machine => (&source.printer.system, &files.machine, "printer_settings_id"),
            Kind::Process => (&source.process.system, &files.process, "print_settings_id"),
            Kind::Filament => return Err(CONFIG_FILE_ERROR.into()),
        };
        if loaded.name != *named {
            return Err(CONFIG_FILE_ERROR.into());
        }
        let wanted = !named.is_empty() && given.as_ref().is_none_or(|g| g.name.is_empty());
        let names = |key| loaded.config.strings(key).unwrap_or_default().to_vec();
        if loaded.kind == Kind::Machine {
            source.upward = names("upward_compatible_machine");
            if wanted {
                source.check_size(&loaded.config)?;
            }
        } else {
            source.printers = names("compatible_printers");
        }
        if wanted {
            loaded.config.set(id, Value::String(loaded.name.clone())).map_err(invalid)?;
            let slot =
                if loaded.kind == Kind::Machine { &mut files.current_machine } else { &mut files.current_process };
            *slot = Some(loaded);
        }
    }
    let names = run.list("uptodate_filaments");
    if files.filament_count > 0 || names.is_empty() {
        return Ok(());
    }
    if names.len() != source.filaments.len() {
        return Err(INVALID_PARAMS.into());
    }
    for (index, file) in names.iter().enumerate() {
        let loaded = run.presets.load(file, &mut run.report)?;
        if loaded.kind != Kind::Filament || loaded.name != source.filaments[index].system {
            return Err(CONFIG_FILE_ERROR.into());
        }
        files.filaments.push(Slot { number: index + 1, loaded, refreshed: true });
    }
    Ok(())
}

/// `update_full_config` for a project that keeps its printer or process: takes all that the project has not changed.
/// `column` is where it lists its changes.
fn take_current(config: &mut DynamicConfig, from: &DynamicConfig, column: usize, skip_gcodes: bool) -> Result<()> {
    let mut own = own_keys(config, column);
    let count = own.len();
    if skip_gcodes {
        own.retain(|k| !(from.has(k) && is_gcode(k)));
    }
    for (key, value) in from.iter().filter(|(k, _)| !NOT_MERGED.contains(k) && !own.contains(*k)) {
        option(config, key).set(value).map_err(invalid)?;
    }
    if own.len() != count {
        strings(config, "different_settings_to_system")[column] = escape_strings(&Vec::from_iter(own));
    }
    Ok(())
}

/// The settings that a project lists as changed, in alphabetic order.
fn own_keys(config: &mut DynamicConfig, column: usize) -> BTreeSet<String> {
    let mut keys = vec![];
    unescape_strings(&strings(config, "different_settings_to_system")[column], &mut keys);
    keys.into_iter().collect()
}

fn is_gcode(key: &str) -> bool {
    PRINTER_GCODES.contains(&key) || FILAMENT_GCODES.contains(&key)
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

fn is_compatible(process: &DynamicConfig, machine: &DynamicConfig, machine_name: &str) -> bool {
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
    preset("__compat_check", Kind::Process, process).compatible_with(&preset(machine_name, Kind::Machine, machine))
}

/// Whether the printer replaces one that the process of the project was made for. Fails if they do not fit at all.
fn check_compatible(machine: Option<&Loaded>, process: Option<&Loaded>, source: &Source) -> Result<bool> {
    let compatible = match (machine, process) {
        (Some(machine), Some(process)) => is_compatible(&process.config, &machine.config, system_name(machine)),
        (Some(machine), None) => {
            let mut process = source.config.clone();
            if process.strings("compatible_printers").is_none_or(<[_]>::is_empty) && !source.printers.is_empty() {
                process.insert("compatible_printers", Value::Strings(source.printers.clone()));
            }
            let group = process.strings("compatible_machine_expression_group").and_then(<[_]>::first).cloned();
            if process.string("compatible_printers_condition").is_none_or(str::is_empty)
                && let Some(condition) = group.filter(|c| !c.is_empty())
            {
                process.insert("compatible_printers_condition", Value::String(condition));
            }
            is_compatible(&process, &machine.config, system_name(machine))
        }
        (None, Some(process)) => is_compatible(&process.config, &source.config, &source.printer.system),
        (None, None) => source.printers.is_empty() || source.printers.contains(&source.printer.system),
    };
    if compatible {
        return Ok(false);
    }
    let Some(machine) = machine.filter(|m| !source.printer.name.is_empty() && m.name != source.printer.name) else {
        return Err(PROCESS_NOT_COMPATIBLE.into());
    };
    let upward = source.upward.iter().any(|name| name == system_name(machine));
    match process {
        _ if upward => Ok(true),
        None => Ok(true),
        Some(_) if !source.upward.is_empty() => Err(NEW_MACHINE_NOT_SUPPORTED.into()),
        Some(_) => Err(PROCESS_NOT_COMPATIBLE.into()),
    }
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

const FILAMENT_GCODES: &[&str] = &["filament_start_gcode", "filament_end_gcode"];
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
            for key in FILAMENT_GCODES {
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

/// One value per nozzle. A nozzle that the list leaves out takes the first.
pub fn per_nozzle<E: ConfigEnum>(config: &DynamicConfig, keys: &[&str], nozzles: usize, default: E) -> Vec<E> {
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
    /// The command line gives a filament another colour than the project has.
    pub recolored: bool,
    /// The process of the project for its new printer.
    pub process: Option<EmbeddedPreset>,
    /// The nozzle variants before and after a change of the printer, when settings of objects have to follow.
    pub columns: Option<(Vec<String>, Vec<String>)>,
}

/// Adds a setting to those that differ from a preset.
fn add_key(list: &mut String, key: &str) {
    let mut keys = vec![];
    unescape_strings(list, &mut keys);
    if list.is_empty() {
        *list = key.into();
    } else if !keys.iter().any(|k| k == key) {
        list.push(';');
        list.push_str(key);
    }
}

/// The settings that the files, the project and the command line make together.
pub fn merge(run: &mut Run, mut files: Files, source: &Source) -> Result<Project> {
    let count = if source.filaments.is_empty() { files.filament_count } else { source.filaments.len() };
    let mut config = source.config.clone();
    let names: BTreeSet<&str> = files.filaments.iter().map(|s| s.loaded.name.as_str()).collect();
    let mut one_filament = source.native && files.filament_count > 0 && names.len() == 1;
    let update = source.native && run.flag("uptodate");
    let skip_gcodes = run.flag("skip_modified_gcodes");
    // Without any change of its own the project keeps its settings even if the presets are different by now.
    let keep = !update && source.different.iter().all(String::is_empty);
    let kept = if keep { kept_keys(&config) } else { BTreeSet::new() };

    let has_files = [files.machine.is_some(), files.process.is_some()];
    let machine = files.machine.take().filter(|m| !m.name.is_empty());
    let process = files.process.take().filter(|p| !p.name.is_empty());
    if source.native && machine.is_none() {
        for number in 1..=source.filaments.len() {
            if files.filaments.iter().all(|s| s.number != number)
                && let Some(loaded) = source.current_filament(run, number - 1)
            {
                files.filaments.push(Slot { number, loaded, refreshed: true });
            }
        }
        files.filaments.sort_by_key(|s| s.number);
    }
    let switched = check_compatible(machine.as_ref(), process.as_ref(), source)?;
    run.report.upward_machines.clone_from(&source.upward);
    let mut embedded = None;
    if source.native && switched {
        let preset = process_for(source, &config, machine.as_ref().map_or("", |m| system_name(m)))?;
        config.set("print_settings_id", Value::String(preset.name.clone())).map_err(invalid)?;
        embedded = Some(preset);
    }
    let same = [machine.is_none(), process.is_none()];
    if !has_files[0] && files.current_machine.is_none() {
        source.refresh(run, &mut config, Kind::Machine, count + 1, keep)?;
    }
    if !has_files[1] && files.current_process.is_none() {
        source.refresh(run, &mut config, Kind::Process, 0, keep)?;
    }

    strings(&mut config, "different_settings_to_system").resize(count + 2, String::new());
    strings(&mut config, "inherits_group").resize(count + 2, String::new());
    let given = process.as_ref().filter(|_| !source.native);
    let given = given.and_then(|p| p.config.strings("different_settings_to_system")?.first().cloned());
    if let Some(different) = &given {
        strings(&mut config, "different_settings_to_system")[0].clone_from(different);
    }

    let mut printer_name = source.printer.system.clone();
    let new_machine = machine.as_ref().map(|m| system_name(m).to_string());
    if let Some(mut machine) = machine {
        let parent = if machine.is_system { "" } else { machine.inherits() };
        strings(&mut config, "inherits_group")[count + 1] = parent.into();
        strings(&mut config, "different_settings_to_system")[count + 1] = run.presets.different_settings(&machine);
        add_empty_gcodes(&mut machine.config, Kind::Machine);
        take(&mut config, &machine.config)?;
        if machine.name != source.printer.name {
            let model = machine.config.string("printer_model").unwrap_or_default();
            apply_safe_limits(&run.resources, model, &mut config);
        }
        if source.printer.name.is_empty()
            && !run.given.has("curr_bed_type")
            && let Ok(installed) = run.presets.installed()
        {
            let preset = installed.printers.find_parent(&machine.name).map_or(&machine.config, |p| &p.config);
            let bed = installed.default_bed_type(preset).to_i32();
            config.set("curr_bed_type", Value::Enum(bed)).map_err(invalid)?;
        }
        let profile = machine.config.string("default_print_profile").unwrap_or_default();
        files.default_process = profile.into();
        printer_name = machine.name;
    }
    if let Some(mut now) = files.current_machine.filter(|_| same[0]) {
        add_empty_gcodes(&mut now.config, Kind::Machine);
        take_current(&mut config, &now.config, count + 1, skip_gcodes)?;
    }
    let nozzles = config.floats("nozzle_diameter").map_or(1, <[f64]>::len);

    strings(&mut config, "print_compatible_printers");
    if update && same[1] {
        let list = &mut strings(&mut config, "different_settings_to_system")[0];
        let mut keys = vec![];
        unescape_strings(list, &mut keys);
        if let Some(at) = keys.iter().position(|k| k == "compatible_printers") {
            keys.swap_remove(at);
            *list = escape_strings(&keys);
        }
        strings(&mut config, "print_compatible_printers").clone_from(&source.printers);
        if let Some(now) = &files.current_process {
            take_current(&mut config, &now.config, 0, skip_gcodes)?;
        }
    }
    let new_process = process.is_some();
    if let Some(process) = process {
        let parent = if process.is_system { "" } else { process.inherits() };
        strings(&mut config, "inherits_group")[0] = parent.into();
        let different = given.filter(|d| !d.is_empty()).unwrap_or_else(|| run.presets.different_settings(&process));
        strings(&mut config, "different_settings_to_system")[0] = different;
        let printers = process.config.strings("compatible_printers").unwrap_or_default().to_vec();
        *strings(&mut config, "print_compatible_printers") = printers;
        take(&mut config, &process.config)?;
    }
    for key in [MACHINE.variant, PROCESS.variant] {
        option(&mut config, key);
    }
    // A preset may bring shorter lists.
    for key in ["different_settings_to_system", "inherits_group"] {
        let texts = strings(&mut config, key);
        texts.resize(texts.len().max(count + 2), String::new());
    }

    let typed = run.extra.enums("nozzle_volume_type").is_some_and(|v| !v.is_empty());
    let from = if typed { &run.extra } else { &config };
    let keys = ["nozzle_volume_type", "default_nozzle_volume_type"];
    let volumes: Vec<NozzleVolumeType> = per_nozzle(from, &keys, nozzles, NozzleVolumeType::Standard);
    let numbers = Value::Enums(volumes.iter().map(|v| v.to_i32()).collect());
    if run.extra.has("nozzle_volume_type") {
        run.extra.set("nozzle_volume_type", numbers.clone()).map_err(invalid)?;
    }
    config.set("nozzle_volume_type", numbers).map_err(invalid)?;
    let drives = per_nozzle(&config, &["extruder_type"], nozzles, ExtruderType::DirectDrive);

    let mut columns = None;
    if switched {
        strings(&mut config, "print_compatible_printers").extend(new_machine);
        add_key(&mut strings(&mut config, "different_settings_to_system")[0], "compatible_printers");
        let variants = |c: &DynamicConfig, key| c.strings(key).map_or(0, <[_]>::len);
        let of_process = if new_process || update { &config } else { &source.config };
        if source.volumes.len() != nozzles
            || variants(of_process, PROCESS.variant) != variants(&config, MACHINE.variant)
        {
            let old = config.strings(PROCESS.variant).unwrap_or_default().to_vec();
            if !new_process {
                if files.default_process.is_empty() {
                    return Err(CONFIG_FILE_ERROR.into());
                }
                let file = run.resources.join(format!("profiles/BBL/process_full/{}.json", files.default_process));
                let default = run.presets.load(&file.to_string_lossy(), &mut run.report)?;
                if default.kind != Kind::Process || !default.is_system {
                    return Err(CONFIG_FILE_ERROR.into());
                }
                let widens = source.volumes.len() <= 1 && nozzles > 1 && variants(of_process, PROCESS.variant) == 1;
                let done = if widens {
                    config.widen_process(&default.config).map_err(invalid)?
                } else {
                    let own = drives.iter().zip(&volumes).map(|(d, v)| get_extruder_variant_string(*d, *v));
                    config.exchange_process(&default.config, &own.collect::<Vec<_>>())
                };
                if !done {
                    return Err(CONFIG_FILE_ERROR.into());
                }
            }
            columns = Some((old, config.strings(MACHINE.variant).unwrap_or_default().to_vec()));
        }
    }

    if files.filament_count > 0 || update || !files.filaments.is_empty() {
        merge_filaments(run, &mut config, files.filaments, count, keep, &kept)?;
    }
    if let Some(colours) = run.extra.strings("filament_colour") {
        one_filament &= colours.iter().filter(|c| !c.is_empty()).collect::<BTreeSet<_>>().len() <= 1;
    }
    let recolored = flush_volumes(run, &mut config, count, &source.volumes, &drives, &volumes)?;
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
    // The window of the original only warns of such values when it loads a project. It corrects this height, which the
    // window here does not do yet.
    let window = std::env::var_os("ORCA_GUI_PROGRESS").is_some();
    let mut errors = config.validate(true);
    errors.retain(|key, _| !window || key == "layer_height");
    if !errors.is_empty() {
        eprintln!("Param values in 3mf/config error: ");
        errors.iter().for_each(|(key, error)| eprintln!("{key}: {error}"));
        return Err(INVALID_VALUES.into());
    }
    if source.has_unknown_wrapping_detection() {
        config.set("enable_wrapping_detection", Value::Bool(false)).map_err(invalid)?;
    }
    if one_filament && !needs_tower(run, &config) {
        config.set("enable_prime_tower", Value::Bool(false)).map_err(invalid)?;
        add_key(&mut strings(&mut config, "different_settings_to_system")[0], "enable_prime_tower");
    }
    if std::env::var_os("ORCA_GUI_PROGRESS").is_some() {
        like_window(&mut config)?;
    }
    Ok(Project { config, printer_name, filament_count: count, nozzles, recolored, process: embedded, columns })
}

/// The original window slices `full_config` as it is. It leaves out the lists without an entry, and its
/// thumbnail sizes were not written anew by reading a project.
fn like_window(config: &mut DynamicConfig) -> Result<()> {
    for key in [
        "compatible_machine_expression_group",
        "compatible_process_expression_group",
        "different_settings_to_system",
        "inherits_group",
    ] {
        if config.strings(key).is_some_and(|all| all.iter().all(String::is_empty)) {
            config.remove(key);
        }
    }
    if let Ok(sizes) = std::env::var("ORCA_GUI_THUMBNAIL_SIZES") {
        config.insert("thumbnails", Value::String(sizes));
    }
    if let Ok(text) = std::env::var("ORCA_GUI_TOWER_POSITIONS") {
        let positions: [Vec<f64>; 2] = serde_json::from_str(&text).map_err(invalid)?;
        for (key, axis) in ["wipe_tower_x", "wipe_tower_y"].into_iter().zip(positions) {
            if !axis.is_empty() {
                config.insert(key, Value::Floats(axis));
            }
        }
    }
    Ok(())
}

/// The process of the project as a preset that works with another printer too.
fn process_for(source: &Source, config: &DynamicConfig, printer: &str) -> Result<EmbeddedPreset> {
    let name = &source.process.name;
    let own = source.presets.iter().find(|p| p.name == *name).cloned();
    let known = own.is_some();
    let mut preset = own.unwrap_or_else(|| EmbeddedPreset {
        kind: PresetKind::Process,
        name: name.clone(),
        version: "0.0.0.0".into(),
        config: DynamicConfig::default(),
    });
    if !known {
        // What the project does not say gets its default.
        preset.config.apply_only(config, Kind::Process.keys(), false).map_err(invalid)?;
        *strings(&mut preset.config, "compatible_printers") = source.printers.clone();
        if source.process.system != *name {
            let parent = Value::String(source.process.system.clone());
            preset.config.set("inherits", parent).map_err(invalid)?;
        }
    }
    let printers = strings(&mut preset.config, "compatible_printers");
    if !known || !printers.iter().any(|p| p == printer) {
        printers.push(printer.into());
    }
    preset.name += "(auto)";
    preset.config.set("print_settings_id", Value::String(preset.name.clone())).map_err(invalid)?;
    Ok(preset)
}

/// Whether a project needs its prime tower even if all its filaments become the same.
fn needs_tower(run: &Run, config: &DynamicConfig) -> bool {
    let area = matches!(config.get("wrapping_exclude_area").map(|o| &o.value), Some(Value::Points(p)) if !p.is_empty());
    let mixed = config.bools("filament_is_mixed").is_some_and(|m| m.iter().any(|m| *m != 0));
    area && config.bool("enable_wrapping_detection") == Some(true) || mixed || is_smooth_timelapse(run, config)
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
    if texts.len() <= slot {
        let first = texts.first().cloned().unwrap_or_default();
        texts.resize(slot + 1, first);
    }
    texts[slot] = text.into();
}

fn merge_filaments(
    run: &Run,
    config: &mut DynamicConfig,
    mut filaments: Vec<Slot>,
    count: usize,
    keep: bool,
    kept: &BTreeSet<String>,
) -> Result<()> {
    let (mut starts, mut old_sizes) = slots(config, count);
    // More filaments than the project has come after its own. The original reads and writes beyond its lists for them.
    let last = filaments.iter().map(|s| s.number).max().unwrap_or(0);
    let end = starts.last().map_or(0, |start| start + old_sizes[count - 1]);
    starts.resize(count.max(last), end);
    old_sizes.resize(count.max(last), 0);
    let mut new_sizes = old_sizes.clone();
    let variant = "filament_extruder_variant";
    let standard = get_extruder_variant_string(ExtruderType::DirectDrive, NozzleVolumeType::Standard);
    for loaded in filaments.iter().map(|s| &s.loaded) {
        for key in FILAMENT_OPTIONS_WITH_VARIANT.iter().filter(|k| **k != variant && loaded.config.has(k)) {
            option(config, key);
        }
    }
    normalize_filament_values(config).map_err(invalid)?;
    for (index, Slot { number, loaded, refreshed }) in filaments.iter_mut().enumerate() {
        let filament = *number - 1;
        let applied = |key: &str, result: std::result::Result<(), ConfigError>| {
            result.map_err(|e| {
                eprintln!("filament {}: option {key} could not be applied: {e}", filament + 1);
                CONFIG_FILE_ERROR
            })
        };
        let different = if *refreshed { String::new() } else { run.presets.different_settings(loaded) };
        add_empty_gcodes(&mut loaded.config, Kind::Filament);
        let mut own = BTreeSet::new();
        if !*refreshed {
            set_text(config, "filament_settings_id", count, filament, &loaded.name);
            loaded.config.remove("filament_settings_id");
            let parent = if loaded.is_system { "" } else { loaded.inherits() };
            for (key, text) in [("different_settings_to_system", different.as_str()), ("inherits_group", parent)] {
                if let Some(slot) = strings(config, key).get_mut(filament + 1) {
                    *slot = text.into();
                }
            }
        } else if keep {
            own.clone_from(kept);
        } else {
            own = own_keys(config, filament + 1);
        }
        if *refreshed && run.flag("skip_modified_gcodes") {
            // The project loses its own scripts.
            let count = own.len();
            own.retain(|k| !(loaded.config.has(k) && is_gcode(k)));
            if own.len() != count && !keep {
                strings(config, "different_settings_to_system")[filament + 1] =
                    escape_strings(&own.iter().collect::<Vec<_>>());
            }
        }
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
            if own.contains(key) {
                // Only the values for other nozzles than those of the project are new.
                if FILAMENT_OPTIONS_WITH_VARIANT.contains(&key) {
                    let target = config.get_mut(key).ok_or(CONFIG_FILE_ERROR)?;
                    let mut source = source.clone();
                    if !source.is_empty() && target.len().unwrap_or(0) < start + old_size {
                        applied(key, target.resize(start + old_size, Some(&source)))?;
                    }
                    applied(key, target.set_with_restore_2(&mut source, &old, start, old_size, keep))?;
                }
                continue;
            }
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
        let places: Vec<i32> = old.iter().map(|i| if *i < 0 { start as i32 } else { *i }).collect();
        for key in FILAMENT_OPTIONS_WITH_VARIANT.iter().filter(|k| !loaded.config.has(k)) {
            if let Some(target) = config.get_mut(key).filter(|t| t.len().is_some_and(|n| n >= start + old_size)) {
                let mut values = target.clone();
                applied(key, target.set_with_restore_2(&mut values, &places, start, old_size, true))?;
            }
        }
        for later in starts.iter_mut().skip(index + 1) {
            *later = (*later + new.len()).saturating_sub(old_size);
        }
    }

    let none = DynamicConfig::default();
    let of = |number| filaments.iter().find(|f| f.number == number).map(|f| &f.loaded.config);
    let all: Option<Vec<_>> = (1..=count).map(of).collect();
    if !keep || filaments.iter().any(|f| !f.refreshed) {
        if let Some(all) = all {
            config.set_filament_dev_options(&all, &[]).map_err(invalid)?;
        }
    } else {
        let all: Vec<_> = (1..=count).map(|number| of(number).unwrap_or(&none)).collect();
        let kept: Vec<&str> = kept.iter().map(String::as_str).collect();
        config.set_filament_dev_options(&all, &kept).map_err(invalid)?;
    }
    if let Some(size) = config.strings(variant).map(<[String]>::len) {
        let owners = (1..).zip(&new_sizes).take(count).flat_map(|(i, n)| std::iter::repeat_n(i, *n));
        *ints(config, "filament_self_index") = owners.chain(std::iter::repeat(1)).take(size).collect();
    }
    Ok(())
}

/// Colours of the filaments and the volumes to purge between them. Returns whether a colour changes.
fn flush_volumes(
    run: &mut Run,
    config: &mut DynamicConfig,
    count: usize,
    old_volumes: &[NozzleVolumeType],
    drives: &[ExtruderType],
    volumes: &[NozzleVolumeType],
) -> Result<bool> {
    let nozzles = volumes.len();
    let grown = count > 0 && config.strings("filament_colour").is_none_or(|c| c.len() < count);
    if grown {
        strings(config, "filament_colour").resize(count, "#FFFFFF".into());
    }
    let typed = run.extra.has("filament_colour");
    let changed = grown || typed || !config.has("flush_volumes_matrix") || volumes != old_volumes;
    if !config.has("filament_colour") {
        run.log_warning("no filament colors found in projects");
        return Ok(false);
    }
    if !changed {
        return Ok(false);
    }
    let mut recolored = false;
    if let Some(Value::Strings(colours)) = run.extra.remove("filament_colour").map(|o| o.value) {
        for (old, new) in strings(config, "filament_colour").iter_mut().zip(colours) {
            if !new.is_empty() {
                recolored |= parse_color4(old) != parse_color4(&new);
                *old = new;
            }
        }
    }
    let colours: Vec<_> = strings(config, "filament_colour").iter().map(|c| parse_color4(c)).collect();
    let count = colours.len();
    if count == 0 {
        run.log_warning("filament colors count is 0 in projects");
        return Ok(recolored);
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
    Ok(recolored)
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
