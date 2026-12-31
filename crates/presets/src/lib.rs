//! Local OrcaSlicer preset collections and vendor profiles (Preset.cpp and PresetBundle.cpp).
mod app;
mod bed_asset;
mod legacy;
pub use app::AppConfig;
pub use bed_asset::{bed_asset_too_large, portable_bed_asset_path};
pub use legacy::{LegacyFilament, LegacyPrinters, Migration, legacy_printers};
mod archive;
pub use archive::{Imported, Overwrite};
mod bundles;
pub use bundles::Bundle;
mod bundle;
mod cache;
pub use cache::{validate_vendor_cache, vendor_version};
mod collection;
use cache::{Entry, Vendor};
use rayon::prelude::*;
mod export;
pub use collection::dirty_between;
pub use export::{Exports, Failure};
mod folder;
mod physical;
mod project;
pub mod publish;
use orca_config::{
    DynamicConfig, SubstitutionContext, Value, escape::unescape_strings, keys::*, placeholder::PlaceholderParser,
    variants::is_filament_extruder_override_key,
};
pub use physical::{PhysicalPrinter, PhysicalPrinters};
use serde_json::Value as Json;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path},
};
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const LIBRARY: &str = "OrcaFilamentLibrary";
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Machine,
    Filament,
    Process,
}
impl Kind {
    pub const ALL: [Self; 3] = [Self::Machine, Self::Filament, Self::Process];
    pub fn name(self) -> &'static str {
        match self {
            Self::Machine => "machine",
            Self::Filament => "filament",
            Self::Process => "process",
        }
    }
    // Key sets from the three default PresetBundle presets, dumped by oracle/presets.
    pub fn keys(self) -> impl Iterator<Item = &'static str> {
        match self {
            Self::Machine => include_str!("machine.txt"),
            Self::Filament => include_str!("filament.txt"),
            Self::Process => include_str!("process.txt"),
        }
        .lines()
    }
    pub fn defaults(self) -> DynamicConfig {
        let mut c = DynamicConfig::default();
        for key in self.keys() {
            let opt = c.get_or_create(key).expect("preset option");
            if is_filament_extruder_override_key(key) && opt.nullable && !opt.is_empty() {
                opt.set_at_to_nil(0);
            }
        }
        if self == Self::Filament {
            c.insert("filament_settings_id", Value::Strings(vec![String::new()]));
        }
        c
    }
}

pub fn setting_id(vendor: &str, kind: Kind, name: &str) -> String {
    if vendor.is_empty() || name.is_empty() {
        return String::new();
    }
    let ns = Uuid::from_u128(0xc1f4d9e27a3b5c8d9e0f1a2b3c4d5e6f);
    let mut id = Uuid::new_v5(&ns, format!("{vendor}/{}/{name}", kind.name()).as_bytes()).as_u128();
    let mut result = [0; 16];
    for digit in result.iter_mut().rev() {
        *digit = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"[(id % 62) as usize];
        id /= 62;
    }
    String::from_utf8(result.to_vec()).unwrap()
}

#[derive(Clone, Debug)]
pub struct Preset {
    pub name: String,
    pub kind: Kind,
    pub vendor: Option<String>,
    pub alias: String,
    pub renamed_from: Vec<String>,
    pub filament_id: String,
    pub setting_id: String,
    pub description: String,
    /// The version in the file of a user preset. A system preset has that of its vendor.
    pub version: String,
    pub config: DynamicConfig,
    pub excluded_from: BTreeSet<String>,
}
impl Preset {
    pub fn inherits(&self) -> &str {
        self.config.string("inherits").unwrap_or_default()
    }
    pub fn compatible_with(&self, target: &Self) -> bool {
        let mut extra = DynamicConfig::default();
        let (key, overrides) = match target.kind {
            Kind::Machine => {
                if self.excluded_from.contains(&target.name) || self.excluded_from.contains(target.inherits()) {
                    return false;
                }
                extra.insert("printer_preset", Value::String(target.name.clone()));
                if let Some(n) = target.config.floats("nozzle_diameter") {
                    extra.insert("num_extruders", Value::Int(n.len() as i32));
                }
                ("compatible_printers", Some(&extra))
            }
            Kind::Process => ("compatible_prints", None),
            Kind::Filament => return true,
        };
        let names = self.config.strings(key).unwrap_or_default();
        if !names.is_empty() {
            return target.name.is_empty()
                || names.contains(&target.name)
                || (target.kind == Kind::Machine
                    && target.vendor.is_none()
                    && names.iter().any(|s| s == target.inherits()));
        }
        let condition = self.config.string(&format!("{key}_condition")).unwrap_or_default();
        condition.is_empty()
            || PlaceholderParser::evaluate_boolean_expression(condition, &target.config, overrides).unwrap_or(true)
    }
}

fn extend(c: &mut DynamicConfig, base: &DynamicConfig) -> Result<()> {
    let n = c
        .strings("printer_extruder_variant")
        .map(<[_]>::len)
        .or_else(|| c.floats("nozzle_diameter").map(<[_]>::len))
        .unwrap_or(1);
    let groups = [
        (PRINT_OPTIONS_WITH_VARIANT, c.strings("print_extruder_variant").map_or(1, <[String]>::len)),
        (FILAMENT_OPTIONS_WITH_VARIANT, c.strings("filament_extruder_variant").map_or(1, <[String]>::len)),
        (PRINTER_OPTIONS_WITH_VARIANT_1, n),
        (PRINTER_OPTIONS_WITH_VARIANT_2, n * 2),
    ];
    for (keys, len) in groups {
        for &key in keys {
            if let Some(opt) = c.get_mut(key) {
                if opt.is_nil() && base.has(key) && !is_filament_extruder_override_key(key) {
                    opt.clear();
                }
                opt.resize(len, base.get(key))?;
            }
        }
    }
    Ok(())
}
pub fn normalize(c: &mut DynamicConfig) -> Result<()> {
    let mut n = 1;
    if c.bool("single_extruder_multi_material") == Some(false) {
        if let Some(ds) = c.floats("nozzle_diameter") {
            n = ds.len();
            c.set_num_extruders(n)?;
        }
    } else if let Some(ds) = c.floats("filament_diameter") {
        n = ds.len();
        c.set_num_filaments(n);
    }
    if c.has("filament_diameter") {
        for key in Kind::Filament.keys() {
            if matches!(key, "compatible_printers" | "compatible_prints")
                || FILAMENT_OPTIONS_WITH_VARIANT.contains(&key)
                || FILAMENT_DEV_OPTIONS.contains(&key)
            {
                continue;
            }
            if let Some(v) = c.get_mut(key).filter(|v| v.is_vector()) {
                let default = orca_config::defs::PRINT_CONFIG.get(key).unwrap().default_option();
                v.resize(n, Some(&default))?;
            }
        }
    }
    Ok(())
}

pub const DEFAULT_FILAMENT: &str = "Default Filament";

#[derive(Clone, Default, Debug)]
pub struct PresetCollection {
    default_filament: Option<Preset>,
    pub presets: BTreeMap<String, Preset>,
    pub edited: Option<Preset>,
    pub renamed: BTreeMap<String, String>,
    embedded: BTreeMap<String, String>,
    /// Files whose presets got something added while loading: name, path and version.
    completed: Vec<(String, std::path::PathBuf, String)>,
}
#[derive(Clone, Debug, Default)]
pub struct VendorProfile {
    pub name: String,
    pub version: String,
    pub config_update_url: String,
    pub models: BTreeMap<String, PrinterModel>,
    /// The names of the models in the order of the vendor index.
    pub order: Vec<String>,
}
#[derive(Clone, Debug, Default)]
pub struct PrinterModel {
    pub name: String,
    pub model_id: String,
    pub sla: bool,
    pub family: String,
    pub variants: Vec<String>,
    pub default_materials: Vec<String>,
    pub unsupported_beds: Vec<String>,
    pub bed_model: String,
    pub bed_texture: String,
    pub image_bed_type: String,
    pub bottom_texture_end_name: String,
    pub use_double_extruder_default_texture: String,
    pub bottom_texture_rect: String,
    pub bottom_texture_rect_longer: String,
    pub middle_texture_rect: String,
    pub hotend_model: String,
}
impl PrinterModel {
    fn parse(j: &Json) -> Self {
        let text = |k: &str| field(j, k).to_owned();
        let sorted = |k: &str| {
            list(field(j, k)).into_iter().filter(|v| !v.is_empty()).collect::<BTreeSet<_>>().into_iter().collect()
        };
        let mut variants = list(field(j, "nozzle_diameter"));
        let mut seen = BTreeSet::new();
        variants.retain(|v| seen.insert(v.clone()));
        Self {
            name: text("name"),
            model_id: text("model_id"),
            sla: field(j, "machine_tech").starts_with("SL"),
            family: text("family"),
            variants,
            default_materials: sorted("default_materials"),
            unsupported_beds: sorted("not_support_bed_type"),
            bed_model: text("bed_model"),
            bed_texture: text("bed_texture"),
            image_bed_type: text("image_bed_type"),
            bottom_texture_end_name: text("bottom_texture_end_name"),
            use_double_extruder_default_texture: text("use_double_extruder_default_texture"),
            bottom_texture_rect: text("bottom_texture_rect"),
            bottom_texture_rect_longer: text("bottom_texture_rect_longer"),
            middle_texture_rect: text("middle_texture_rect"),
            hotend_model: text("hotend_model"),
        }
    }
}
#[derive(Clone, Debug)]
pub struct PresetBundle {
    pub printers: PresetCollection,
    pub physical_printers: PhysicalPrinters,
    pub filaments: PresetCollection,
    pub prints: PresetCollection,
    pub vendors: BTreeMap<String, VendorProfile>,
    pub warnings: Vec<String>,
    pub failed_vendors: BTreeMap<String, String>,
    pub filament_names: Vec<String>,
    pub extruder_ams_count: Vec<String>,
    pub project_config: DynamicConfig,
}
fn field<'a>(j: &'a Json, k: &str) -> &'a str {
    j[k].as_str().unwrap_or_default()
}
fn list(s: &str) -> Vec<String> {
    let mut v = vec![];
    unescape_strings(s, &mut v);
    v
}
fn read(path: &Path) -> Result<Json> {
    let b = fs::read(path)?;
    Ok(serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b))?)
}
fn subpath(dir: &Path, entry: &Json) -> Result<std::path::PathBuf> {
    let path = Path::new(field(entry, "sub_path"));
    if path.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err("invalid sub_path".into());
    }
    Ok(dir.join(path))
}
type Bases = BTreeMap<String, (DynamicConfig, String)>;
impl PresetBundle {
    pub fn collection(&self, k: Kind) -> &PresetCollection {
        match k {
            Kind::Machine => &self.printers,
            Kind::Filament => &self.filaments,
            Kind::Process => &self.prints,
        }
    }
    pub fn collection_mut(&mut self, k: Kind) -> &mut PresetCollection {
        match k {
            Kind::Machine => &mut self.printers,
            Kind::Filament => &mut self.filaments,
            Kind::Process => &mut self.prints,
        }
    }
    pub fn load_vendors(root: &Path, names: &[String], ctx: &mut SubstitutionContext) -> Result<Self> {
        Self::load_sources(root, names, None, ctx)
    }
    /// A vendor for one of its presets, with the library that its filaments may inherit from. The vendor
    /// comes from its JSON files unless `cached`; a library that is installed only as a cache is read from it.
    pub fn load_source_vendor(root: &Path, id: &str, cached: bool, ctx: &mut SubstitutionContext) -> Result<Self> {
        let mut names = vec![id.to_owned()];
        if id != LIBRARY && ["json", "opc"].iter().any(|ext| root.join(format!("{LIBRARY}.{ext}")).is_file()) {
            names.push(LIBRARY.into());
        }
        Self::load_sources(root, &names, (!cached).then_some(id), ctx)
    }
    /// `find_preset_vendor`: the first vendor in `root` that lists the preset, hidden ones included.
    pub fn find_vendor(root: &Path, kind: Kind, name: &str) -> Option<String> {
        let lists = |id: &String| {
            let manifest = root.join(format!("{id}.json"));
            if manifest.exists() {
                let list = read(&manifest).map(|j| j[format!("{}_list", kind.name())].clone()).unwrap_or_default();
                return list.as_array().is_some_and(|l| l.iter().any(|e| e["name"] == name));
            }
            let cache = cache::load(&root.join(format!("{id}.opc")), id, &manifest);
            cache.is_ok_and(|v| {
                cache::KINDS.iter().zip(&v.entries).any(|(k, l)| *k == kind && l.iter().any(|e| e.name == name))
            })
        };
        vendor_names(root).ok()?.into_iter().find(lists)
    }
    fn load_sources(
        root: &Path,
        names: &[String],
        source: Option<&str>,
        ctx: &mut SubstitutionContext,
    ) -> Result<Self> {
        let rule = match ctx.rule {
            orca_config::SubstitutionRule::EnableSystemSilent => orca_config::SubstitutionRule::EnableSilent,
            orca_config::SubstitutionRule::EnableSilentDisableSystem => orca_config::SubstitutionRule::Disable,
            rule => rule,
        };
        let load = |id: &String, library: &Bases| {
            let mut one = Self::default();
            let mut local = SubstitutionContext::new(rule);
            let allow_cache = source.is_none()
                || (id == LIBRARY && source != Some(LIBRARY) && !root.join(format!("{id}.json")).exists());
            let bases = one.vendor(root, id, library, &mut local, allow_cache);
            (one, local, bases)
        };
        if !names.iter().all(|id| valid_name(id)) {
            return Err("invalid vendor name".into());
        }
        // The filaments of the vendors build on the library.
        let (first, others): (Vec<_>, Vec<_>) = names.iter().partition(|id| *id == LIBRARY);
        let mut library = Bases::new();
        let mut loaded = vec![];
        for id in first {
            let (one, local, bases) = load(id, &library);
            loaded.push((id, one, local, bases.map(|bases| library = bases)));
        }
        loaded.par_extend(others.into_par_iter().map(|id| {
            let (one, local, bases) = load(id, &library);
            (id, one, local, bases.map(drop))
        }));
        let mut b = Self::default();
        for (id, mut one, local, result) in loaded {
            if let Err(e) = result {
                b.failed_vendors.insert(id.clone(), e.to_string());
                if id != LIBRARY {
                    continue;
                }
            }
            ctx.substitutions.extend(local.substitutions);
            ctx.unrecognized_keys.extend(local.unrecognized_keys);
            b.vendors.append(&mut one.vendors);
            b.warnings.append(&mut one.warnings);
            for kind in Kind::ALL {
                let incoming = one.collection_mut(kind);
                for (name, preset) in std::mem::take(&mut incoming.presets) {
                    let coll = b.collection_mut(kind);
                    if coll.presets.contains_key(&name) {
                        b.warnings.push(format!("Duplicate preset {name} in {id}"));
                        continue;
                    }
                    coll.presets.insert(name, preset);
                }
            }
        }
        Ok(b)
    }
    pub fn load_system(root: &Path, ctx: &mut SubstitutionContext) -> Result<Self> {
        let names = vendor_names(root)?;
        let mut b = Self::load_vendors(root, &names, ctx)?;
        b.update_system_maps();
        Ok(b)
    }
    /// Like load_system_presets_from_json, build alias exclusions after merging all vendors.
    pub fn update_system_maps(&mut self) {
        for kind in Kind::ALL {
            let coll = self.collection_mut(kind);
            coll.renamed.clear();
            for preset in coll.presets.values_mut() {
                preset.excluded_from.clear();
                for old in &preset.renamed_from {
                    coll.renamed.entry(old.clone()).or_insert_with(|| preset.name.clone());
                }
            }
        }
        let mut exclusions = BTreeMap::<String, BTreeSet<String>>::new();
        for p in self.filaments.presets.values() {
            if let Some(names) = p.config.strings("compatible_printers") {
                exclusions.entry(p.alias.clone()).or_default().extend(names.iter().cloned());
            }
        }
        for p in self.filaments.presets.values_mut() {
            if p.vendor.as_deref() == Some(LIBRARY)
                && p.config.strings("compatible_printers").is_none_or(<[_]>::is_empty)
            {
                p.excluded_from = exclusions.remove(&p.alias).unwrap_or_default();
            }
        }
    }
    fn vendor(
        &mut self,
        root: &Path,
        id: &str,
        library: &Bases,
        ctx: &mut SubstitutionContext,
        allow_cache: bool,
    ) -> Result<Bases> {
        if !valid_name(id) {
            return Err("invalid vendor name".into());
        }
        let manifest = root.join(format!("{id}.json"));
        let cache = root.join(format!("{id}.opc"));
        if allow_cache && cache.is_file() {
            let cached = cache::load(&cache, id, &manifest).and_then(|data| self.install(root, id, library, data));
            if cached.is_ok() || !manifest.exists() {
                return cached;
            }
            *self = Self::default();
        }
        self.install(root, id, library, Self::parse_vendor(root, id, ctx)?)
    }

    fn parse_vendor(root: &Path, id: &str, ctx: &mut SubstitutionContext) -> Result<Vendor> {
        let dir = root.join(id);
        let index = read(&root.join(format!("{id}.json")))?;
        let vendor = VendorProfile {
            name: field(&index, "name").into(),
            version: profile_version(field(&index, "version")).ok_or_else(|| {
                format!(
                    "Vendor {id}'s config version: {} invalid\nSuggest cleaning the directory {} first",
                    field(&index, "version"),
                    root.display()
                )
            })?,
            config_update_url: field(&index, "url").into(),
            models: BTreeMap::new(),
            order: vec![],
        };
        let mut models = Vec::new();
        for entry in index["machine_model_list"].as_array().into_iter().flatten() {
            let model = read(&subpath(&dir, entry)?)?;
            let m = PrinterModel::parse(&model);
            let key = field(entry, "name");
            if !m.variants.is_empty() && !key.is_empty() {
                models.push((key.into(), m));
            }
        }
        let mut data = Vendor { vendor, models, entries: Default::default(), errors: 0 };
        for (kind, entries) in cache::KINDS.into_iter().zip(&mut data.entries) {
            let listed = index[format!("{}_list", kind.name())].as_array().map_or(&[][..], Vec::as_slice);
            let rule = ctx.rule;
            let parse = |entry: &Json| -> Result<_> {
                let mut ctx = SubstitutionContext::new(rule);
                let mut errors = 0;
                let path = subpath(&dir, entry)?;
                let mut src = DynamicConfig::default();
                let failed = || {
                    format!(
                        "Failed loading configuration file {}\nSuggest cleaning the directory {} first",
                        path.display(),
                        root.display()
                    )
                };
                let h = src.load_json_file(&path, &mut ctx, false).map_err(|_| failed())?;
                let get = |k: &str| h.get(k).map_or("", String::as_str);
                let mut name = get("name");
                let hidden = get("instantiation") == "false"
                    || get("instantiation").is_empty() && (name.is_empty() || name.contains("gcode"));
                if name.is_empty() {
                    name = field(entry, "name")
                }

                let instantiation = if hidden { "false" } else { get("instantiation") };
                if !matches!(instantiation, "true" | "false") {
                    errors += 1 + u64::from(!h.contains_key("instantiation"));
                }
                let mut includes = Vec::new();
                if let Some(raw) = h.get("include") {
                    let names: Json = serde_json::from_str(raw)?;
                    for item in names.as_array().map_or(std::slice::from_ref(&names), Vec::as_slice) {
                        if let Some(name) = item.as_str() {
                            includes.push(name.to_owned());
                        } else {
                            errors += 1;
                        }
                    }
                }
                if h.get("inherits").is_some_and(String::is_empty) {
                    return Err(failed().into());
                }
                let entry = Entry {
                    name: name.into(),
                    path: field(entry, "sub_path").into(),
                    src,
                    inherits: get("inherits").into(),
                    includes,
                    description: get("description").into(),
                    instantiation: instantiation.into(),
                    setting_id: get("setting_id").into(),
                    filament_id: get("filament_id").into(),
                    renamed_from: list(get("renamed_from")),
                };
                Ok((entry, errors, ctx))
            };
            // The first failure in the order of the index is the one that counts.
            let parsed: Vec<_> = listed.par_iter().map(|e| parse(e).map_err(|e| e.to_string())).collect();
            for one in parsed {
                let (entry, errors, local) = one?;
                entries.push(entry);
                data.errors += errors;
                ctx.substitutions.extend(local.substitutions);
                for key in local.unrecognized_keys {
                    if !ctx.unrecognized_keys.contains(&key) {
                        ctx.unrecognized_keys.push(key);
                    }
                }
            }
        }
        Ok(data)
    }

    fn install(&mut self, root: &Path, id: &str, library: &Bases, data: Vendor) -> Result<Bases> {
        let mut vendor = data.vendor;
        for (name, model) in data.models {
            if vendor.models.insert(name.clone(), model).is_none() {
                vendor.order.push(name);
            }
        }
        if data.errors != 0 {
            self.warnings.push(format!("{id}: {} vendor parse errors", data.errors));
        }
        let mut retained = Bases::new();
        for (kind, entries) in cache::KINDS.into_iter().zip(data.entries) {
            let mut bases = Bases::new();
            let default = kind.defaults();
            let mut includes = BTreeMap::new();
            for entry in entries {
                let Entry {
                    name,
                    path,
                    src,
                    inherits,
                    includes: layers,
                    description,
                    instantiation,
                    setting_id: mut sid,
                    mut filament_id,
                    mut renamed_from,
                } = entry;
                let name = name.as_str();
                let hidden = instantiation == "false";
                let failed = || {
                    format!(
                        "Failed loading configuration file {}/{}\nSuggest cleaning the directory {} first",
                        root.join(id).display(),
                        path,
                        root.display()
                    )
                };
                let base = if !inherits.is_empty() {
                    let parent = &inherits;
                    let (cfg, fid) = bases.get(parent).or_else(|| library.get(parent)).ok_or_else(failed)?;
                    if kind == Kind::Filament && filament_id.is_empty() {
                        filament_id = fid.clone()
                    }
                    cfg
                } else {
                    &default
                };
                let mut config = base.clone();
                for item in layers {
                    if let Some(delta) = includes.get(&item) {
                        config.merge(delta)
                    } else {
                        self.warnings.push(format!("can not find include {item} for {name}"))
                    }
                }
                config.merge(&src);
                if hidden {
                    let mut delta = DynamicConfig::default();
                    delta.apply_only(&config, config.diff(&default).iter().map(String::as_str), false)?;
                    includes.insert(name.to_owned(), delta);
                }
                extend(&mut config, base)?;
                for k in src.keys().filter(|k| !base.has(k)) {
                    config.remove(k);
                    self.warnings.push(format!("{name}: removed incorrect key {k}"));
                }
                if !hidden || id == "Template" {
                    normalize(&mut config)?;
                    if kind == Kind::Machine {
                        let model = config
                            .string("printer_model")
                            .filter(|s| !s.is_empty())
                            .ok_or("can not find printer_model")?;
                        let variant = config
                            .string("printer_variant")
                            .filter(|s| !s.is_empty())
                            .ok_or("can not find printer_variant")?;
                        let m = vendor.models.get(model).ok_or("can not find printer model in vendor profile")?;
                        if !m.variants.iter().any(|s| s == variant) {
                            return Err(format!("can not find printer_variant in vendor profile: {name}").into());
                        }
                    }
                    if kind == Kind::Filament && filament_id.is_empty() && id != "Template" {
                        return Err(format!("Can not find filament_id for {name}").into());
                    }

                    let mut alias = config.string("alias").unwrap_or_default();
                    if alias.is_empty()
                        && let Some((prefix, suffix)) = name.split_once('@')
                    {
                        alias = prefix.trim_end();
                        if renamed_from.is_empty() {
                            renamed_from.push(format!("{prefix}{suffix}"))
                        }
                    }
                    if alias.is_empty() {
                        alias = name
                    }

                    if sid.is_empty() && instantiation == "true" {
                        sid = setting_id(id, kind, name)
                    }
                    let p = Preset {
                        version: String::new(),
                        name: name.into(),
                        kind,
                        vendor: Some(id.into()),
                        alias: alias.into(),
                        renamed_from,
                        filament_id: filament_id.clone(),
                        setting_id: sid,
                        description,
                        config: config.clone(),
                        excluded_from: BTreeSet::new(),
                    };
                    let coll = self.collection_mut(kind);
                    if coll.presets.insert(name.into(), p).is_some() {
                        return Err(format!("duplicated defines: {name}").into());
                    }
                }
                bases.entry(name.into()).or_insert((config, filament_id));
            }
            if kind == Kind::Filament && id == LIBRARY {
                retained = bases;
            }
        }
        self.vendors.insert(id.into(), vendor);
        Ok(retained)
    }
}
// Semver.hpp renders patch as two base-100 components.
pub fn profile_version(s: &str) -> Option<String> {
    let parts = s.split('.').map(str::parse::<u32>).collect::<std::result::Result<Vec<_>, _>>().ok()?;
    match parts.as_slice() {
        [a, b, p] => Some(format!("{a}.{b}.{}.{}", p / 100, p % 100)),
        [a, b, c, d] => Some(format!("{a}.{b}.{c}.{d}")),
        _ => None,
    }
}
#[test]
fn re3d_version() {
    assert_eq!(profile_version("03.00.13").as_deref(), Some("3.0.0.13"));
}
/// Vendors with a profile or a cache, sorted.
pub fn vendor_names(root: &Path) -> Result<Vec<String>> {
    let mut names = BTreeSet::new();
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.extension().is_some_and(|s| s == "json" || s == "opc")
            && let Some(name) = path.file_stem().and_then(|s| s.to_str()).filter(|s| *s != "blacklist")
        {
            names.insert(name.to_owned());
        }
    }
    Ok(names.into_iter().collect())
}
fn valid_name(s: &str) -> bool {
    !s.is_empty() && !matches!(s, "." | "..") && !s.contains(['/', '\\', '\0'])
}

impl PresetCollection {
    pub fn ordered(&self) -> impl Iterator<Item = &Preset> {
        let generic = |p: &&Preset| p.kind == Kind::Filament && p.name.starts_with("Generic ");
        self.presets.values().filter(generic).chain(self.presets.values().filter(move |p| !generic(p)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn generic_filaments_precede_numbered_brands() {
        let mut c = PresetCollection::default();
        for name in ["3D-Fuel PET CF @System", "Generic ABS", "Genericity"] {
            c.presets.insert(
                name.into(),
                Preset {
                    name: name.into(),
                    kind: Kind::Filament,
                    vendor: None,
                    alias: name.into(),
                    renamed_from: vec![],
                    filament_id: String::new(),
                    setting_id: String::new(),
                    description: String::new(),
                    version: String::new(),
                    config: Kind::Filament.defaults(),
                    excluded_from: BTreeSet::new(),
                },
            );
        }
        assert_eq!(
            c.ordered().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["Generic ABS", "3D-Fuel PET CF @System", "Genericity"]
        );
    }

    /// test_config_variant_expansion.cpp: loading a preset keeps one value per filament variant.
    #[test]
    fn loading_keeps_one_value_per_filament_variant() -> Result<()> {
        let settings = [
            ("enable_pressure_advance", "0,1,0,1"),
            ("pressure_advance", "0.04,0.02,0.04,0.02"),
            ("fan_min_speed", "15,10,15,10"),
            ("fan_max_speed", "15,60,15,60"),
            ("additional_cooling_fan_speed", "70,0,70,0"),
            ("filament_minimal_purge_on_wipe_tower", "0,15,0,15"),
            ("filament_multitool_ramming", "0,1,0,1"),
            ("filament_multitool_ramming_volume", "0,5,0,5"),
            ("filament_multitool_ramming_flow", "10,30,10,30"),
            ("nozzle_temperature_range_low", "190,210,190,210"),
            ("nozzle_temperature_range_high", "255,280,255,280"),
        ];
        let mut context = SubstitutionContext::new(orca_config::SubstitutionRule::Disable);
        let base = DynamicConfig::full_print_config();
        for (key, values) in settings {
            let mut filament = DynamicConfig::default();
            filament.set_deserialize(
                "filament_extruder_variant",
                "Direct Drive Standard;Direct Drive High Flow;Bowden Standard;Bowden High Flow",
                &mut context,
            )?;
            filament.set_deserialize(key, values, &mut context)?;
            let loaded = filament.get(key).unwrap().serialize()?;
            extend(&mut filament, &base)?;
            assert_eq!(filament.get(key).unwrap().serialize()?, loaded, "{key}");
        }
        Ok(())
    }
}

#[test]
fn invalid_inheritance_discards_only_the_failed_vendor() -> Result<()> {
    let dir = std::env::temp_dir().join(format!("preset-vendor-{}", std::process::id()));
    fs::create_dir(&dir)?;
    for vendor in ["Bad", "Good"] {
        let folder = dir.join(vendor);
        fs::create_dir(&folder)?;
        fs::write(
            dir.join(format!("{vendor}.json")),
            serde_json::to_vec(
                &serde_json::json!({"name":vendor,"version":"2.5.5","process_list":[{"name":"Normal","sub_path":"normal.json"}]}),
            )?,
        )?;
        let mut p = serde_json::json!({"name":"Normal","instantiation":"true","renamed_from":"Old","wall_loops":"5"});
        if vendor == "Bad" {
            p["inherits"] = "Unknown".into()
        }
        fs::write(folder.join("normal.json"), serde_json::to_vec(&p)?)?;
    }
    let b = PresetBundle::load_system(&dir, &mut SubstitutionContext::new(orca_config::SubstitutionRule::Enable))?;
    fs::remove_dir_all(&dir)?;
    assert_eq!(b.failed_vendors.len(), 1);
    assert!(b.failed_vendors["Bad"].contains("Bad/normal.json"));
    assert_eq!(b.prints.find("Old").unwrap().vendor.as_deref(), Some("Good"));
    assert_eq!(b.prints.by_alias("Normal").count(), 1);
    Ok(())
}
