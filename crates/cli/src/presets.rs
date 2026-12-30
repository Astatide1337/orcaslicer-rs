//! Settings files given on the command line, with everything they inherit.

use crate::report::{CONFIG_FILE_ERROR, FILE_NOT_FOUND, Report, Result};
use orca_config::escape::escape_strings;
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use orca_presets::{AppConfig, Kind, PresetBundle};
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A settings file after `load_config_file`.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub config: DynamicConfig,
    pub kind: Kind,
    pub name: String,
    pub filament_id: String,
    pub is_system: bool,
}
impl Loaded {
    pub fn inherits(&self) -> &str {
        self.config.string("inherits").unwrap_or_default()
    }
}

/// Reads settings files and keeps the vendors that they belong to.
#[derive(Debug, Default)]
pub struct Presets {
    vendors: BTreeMap<PathBuf, PresetBundle>,
    /// The data directory. Without one the original looks in the current directory.
    data: PathBuf,
    /// The vendors that come with the program.
    profiles: PathBuf,
    installed: OnceCell<std::result::Result<PresetBundle, Reason>>,
}

type Reason = String;

impl Presets {
    pub fn new(data: PathBuf, profiles: PathBuf) -> Self {
        Self { data, profiles, ..Self::default() }
    }

    /// Presets of the data directory: those installed and those of the user.
    pub fn installed(&self) -> std::result::Result<&PresetBundle, &Reason> {
        self.installed
            .get_or_init(|| load_installed(&self.data).map_err(|e| format!("Failed to load presets: {e}")))
            .as_ref()
    }

    /// `cli_different_settings`: what a preset of a user changes of its parent.
    pub fn different_settings(&self, preset: &Loaded) -> String {
        let parent = preset.inherits();
        if preset.is_system || parent.is_empty() {
            return String::new();
        }
        let Ok(bundle) = self.installed() else { return String::new() };
        let Some(parent) = bundle.collection(preset.kind).find_parent(parent) else { return String::new() };
        let mut keys = preset.config.diff(&parent.config);
        keys.retain(|k| !NOT_COMPARED.contains(&k.as_str()));
        escape_strings(&keys)
    }

    pub fn load(&mut self, file: &str, report: &mut Report) -> Result<Loaded> {
        if !Path::new(file).exists() {
            eprintln!("operator(): can not find setting file: {file}");
            return Err(FILE_NOT_FOUND.into());
        }
        let mut config = DynamicConfig::default();
        let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
        let header = config.load_json_file(Path::new(file), &mut context, true).map_err(|e| {
            eprintln!("operator():Can not load config from file {file}: {e}");
            CONFIG_FILE_ERROR
        })?;
        let text = |key: &str| header.get(key).map_or("", String::as_str);
        let from = text("from");
        if !matches!(from, "system" | "User" | "user") {
            eprintln!("operator():file {file}'s from {from} unsupported");
            return Err(CONFIG_FILE_ERROR.into());
        }
        let is_system = from == "system";
        let given = header.get("type").map(String::as_str);
        let kind = self.resolve(Path::new(file), &mut config, given, is_system).map_err(|reason| {
            eprintln!("operator(): can not resolve preset {file}: {reason}");
            CONFIG_FILE_ERROR
        })?;
        let Some(kind) = kind else {
            eprintln!("operator(): unknown config type {} of file {file} in load-settings", given.unwrap_or_default());
            return Err(CONFIG_FILE_ERROR.into());
        };
        config.normalize_fdm(0);
        report.substitutions(file, &context.substitutions);
        let filament_id = if kind == Kind::Filament { text("filament_id") } else { "" };
        Ok(Loaded { config, kind, name: text("name").into(), filament_id: filament_id.into(), is_system })
    }

    /// `resolve_preset`: replaces `config` with the whole preset when it inherits from another, and finds its kind.
    fn resolve(
        &mut self,
        file: &Path,
        config: &mut DynamicConfig,
        given: Option<&str>,
        is_system: bool,
    ) -> std::result::Result<Option<Kind>, Reason> {
        let known = |name: &str| Kind::ALL.into_iter().find(|k| k.name() == name);
        let kind = given.and_then(known);
        if given.is_some() && config.string("inherits").is_none_or(str::is_empty) {
            return Ok(kind);
        }
        let find = |presets: &mut Self, kind| {
            if is_system { presets.system(file, kind) } else { presets.user(file, kind) }
        };
        match (given, kind) {
            (Some(_), Some(kind)) => {
                *config = find(self, kind)?;
                Ok(Some(kind))
            }
            (Some(name), None) => Err(format!("Unsupported preset type: {name}")),
            (None, _) => {
                let mut found = Kind::ALL.into_iter().filter_map(|k| Some((k, find(self, k).ok()?)));
                let first = found.next().ok_or("Preset type could not be resolved")?;
                if found.next().is_some() {
                    return Err("Preset type is ambiguous".into());
                }
                *config = first.1;
                Ok(Some(first.0))
            }
        }
    }

    fn current(&mut self, kind: Kind, name: &str, vendor: &str) -> Option<&DynamicConfig> {
        let file =
            |root: &Path, extension: &str| Some(root.join(format!("{vendor}.{extension}"))).filter(|f| f.is_file());
        let system = self.data.join("system");
        let installed = file(&system, "json").or_else(|| file(&system, "opc")).is_some();
        let root = if installed { &system } else { &self.profiles };
        let source = file(root, "json").or_else(|| file(root, "opc"))?;
        if !self.vendors.contains_key(&source) {
            let cached = source.extension().is_some_and(|e| e == "opc");
            self.vendors.insert(source.clone(), load_vendor(root, vendor, cached).ok()?);
        }
        self.vendors[&source].collection(kind).find(name).map(|p| &p.config)
    }

    /// The preset that the data directory holds in `file`.
    fn user(&mut self, file: &Path, kind: Kind) -> std::result::Result<DynamicConfig, Reason> {
        let missing = "Preset was not found in the loaded bundle";
        let bundle = self.installed().map_err(Reason::clone)?;
        let file = file.canonicalize().map_err(|e| e.to_string())?;
        let folder = user_folder(&self.data).join(kind.name());
        let is_in = |dir: PathBuf| dir.canonicalize().is_ok_and(|d| Some(d.as_path()) == file.parent());
        if is_in(folder.clone()) || is_in(folder.join("base")) {
            let name = file.file_stem().and_then(|n| n.to_str()).unwrap_or_default();
            let preset = bundle.collection(kind).presets.get(name).filter(|p| p.vendor.is_none());
            return preset.map(|p| p.config.clone()).ok_or_else(|| missing.into());
        }
        let system = self.data.join("system").canonicalize().map_err(|e| e.to_string())?;
        if file.starts_with(system) { self.system(&file, kind) } else { Err(missing.into()) }
    }

    /// The preset in `file` as the vendor that lists the file loads it.
    fn system(&mut self, file: &Path, kind: Kind) -> std::result::Result<DynamicConfig, Reason> {
        let file = file.canonicalize().map_err(|e| e.to_string())?;
        for dir in file.ancestors().skip(1) {
            let (Some(root), Some(vendor)) = (dir.parent(), dir.file_name().and_then(|n| n.to_str())) else { break };
            let manifest = root.join(format!("{vendor}.json"));
            if !manifest.is_file() {
                continue;
            }
            if !self.vendors.contains_key(&manifest) {
                self.vendors.insert(manifest.clone(), load_vendor(root, vendor, false)?);
            }
            let text = std::fs::read(&manifest).map_err(|e| e.to_string())?;
            let list: serde_json::Value = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
            let entries = list[format!("{}_list", kind.name())].as_array().cloned().unwrap_or_default();
            let entry = entries.iter().find(|e| {
                let path = e["sub_path"].as_str().and_then(|p| dir.join(p).canonicalize().ok());
                path.is_some_and(|p| p == file)
            });
            let name = entry.and_then(|e| e["name"].as_str());
            let preset = name.and_then(|n| self.vendors[&manifest].collection(kind).presets.get(n));
            return match preset {
                Some(p) => Ok(p.config.clone()),
                None => Err("Source file is not an instantiated preset in its vendor manifest".into()),
            };
        }
        Err("Preset was not found in the loaded bundle".into())
    }
}

/// Options that say what a preset is rather than how it prints.
const NOT_COMPARED: [&str; 8] = [
    "inherits",
    "compatible_printers",
    "compatible_prints",
    "compatible_printers_condition",
    "compatible_prints_condition",
    "print_settings_id",
    "filament_settings_id",
    "printer_settings_id",
];

fn user_folder(data: &Path) -> PathBuf {
    let settings = AppConfig::load(&data.join("OrcaSlicer.conf")).unwrap_or_default().settings;
    let name = settings["app"]["preset_folder"].as_str().filter(|n| !n.is_empty()).unwrap_or("default");
    data.join("user").join(name)
}

fn load_installed(data: &Path) -> orca_presets::Result<PresetBundle> {
    let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
    let mut bundle = PresetBundle::load_system(&data.join("system"), &mut context)?;
    if let Some(error) = bundle.failed_vendors.values().chain(&bundle.warnings).next() {
        return Err(error.clone().into());
    }
    // A preset with errors is left out.
    bundle.load_user_folder(&user_folder(data), &mut context)?;
    bundle.normalize_compatible_presets();
    Ok(bundle)
}

/// A vendor with the common filaments that its own may build on.
fn load_vendor(root: &Path, vendor: &str, cached: bool) -> std::result::Result<PresetBundle, Reason> {
    let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
    let invalid = |e: &dyn std::fmt::Display| format!("Vendor bundle contains invalid presets: {e}");
    let bundle = PresetBundle::load_source_vendor(root, vendor, cached, &mut context).map_err(|e| invalid(&e))?;
    match bundle.failed_vendors.values().chain(&bundle.warnings).next() {
        Some(error) => Err(invalid(error)),
        None => Ok(bundle),
    }
}

impl crate::run::Run {
    /// Resolve the vendor before loading it. A listed profile that fails to
    /// load is a different failure from a name absent from every manifest.
    pub fn project_preset(&mut self, kind: Kind, name: &str, slot: Option<usize>) -> Option<&DynamicConfig> {
        let profiles = &self.presets.profiles;
        if let Some(vendor) = PresetBundle::find_vendor(profiles, kind, name) {
            return self.presets.current(kind, name, &vendor);
        }
        if profiles.is_dir() {
            self.log_error(&format!("find_preset_vendor Could not find vendor for preset {name}"));
        }
        match slot {
            Some(n) => self.log_warning(&format!("CLI: system filament preset '{name}' not resolved (No vendor lists the preset); filament {n} keeps its values")),
            None => self.log_warning(&format!("CLI: system preset '{name}' not resolved (No vendor lists the preset); the project keeps its values")),
        }
        None
    }
}
