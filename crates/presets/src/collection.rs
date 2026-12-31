//! Selection, edits and local user files (Preset.cpp).
use super::*;
use orca_config::{
    ConfigOption,
    defs::GuiType,
    variants::{self, Columns},
};
use std::{io::Write, path::PathBuf};

impl Kind {
    pub(crate) fn columns(self) -> Columns<'static> {
        match self {
            Self::Machine => variants::MACHINE,
            Self::Filament => variants::FILAMENT,
            Self::Process => variants::PROCESS,
        }
    }
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or("missing parent directory")?;
    fs::create_dir_all(dir)?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = file.write_all(bytes).and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    Ok(result?)
}
pub(super) fn local_info(id: &str, base: &str) -> String {
    format!("sync_info = \nuser_id = \nsetting_id = {id}\nbase_id = {base}\nupdated_time = 0\n")
}
/// Replace one field of an .info file, keeping the others.
fn set_info(path: &Path, text: &str, key: &str, value: &str) -> Result<()> {
    let mut out = String::new();
    for line in text.lines() {
        match line.split_once('=') {
            Some((k, _)) if k.trim() == key => out.push_str(&format!("{key} = {value}")),
            _ => out.push_str(line),
        }
        out.push('\n');
    }
    write_atomic(path, out.as_bytes())
}

fn user_alias(kind: Kind, name: &str, config: &DynamicConfig) -> String {
    if kind == Kind::Filament
        && config.string("inherits") == Some("")
        && let Some((prefix, _)) = name.split_once('@')
        && !prefix.trim_end().is_empty()
    {
        return prefix.trim_end().to_owned();
    }
    name.into()
}
impl Preset {
    pub(super) fn read_info(&mut self, path: &Path) {
        if let Ok(info) = fs::read_to_string(path.with_extension("info"))
            && let Some(id) = info
                .lines()
                .filter_map(|line| line.split_once('='))
                .find_map(|(k, v)| (k.trim() == "setting_id").then_some(v.trim()))
            && id != "null"
        {
            self.setting_id = id.into();
        }
    }

    fn set_user_name(&mut self, name: &str) {
        self.name = name.into();
        self.alias = user_alias(self.kind, name, &self.config);
        match self.kind {
            Kind::Machine => self.config.insert("printer_settings_id", Value::String(name.into())),
            Kind::Process => self.config.insert("print_settings_id", Value::String(name.into())),
            Kind::Filament => self.config.insert("filament_settings_id", Value::Strings(vec![name.into()])),
        }
    }
}
impl PresetCollection {
    /// Whether the preset exists in the open project only.
    pub fn is_embedded(&self, name: &str) -> bool {
        self.embedded.contains_key(name)
    }
    /// CreatePresetsDialog::get_filament_id identifies the same material across printers.
    pub fn filament_id_for(&self, alias: &str) -> String {
        if let Some(p) = self.ordered().find(|p| {
            p.name.split_once(" @").is_some_and(|(n, _)| n == alias)
                && !p.filament_id.is_empty()
                && p.filament_id != "null"
        }) {
            return p.filament_id.clone();
        }
        let make_id = |s: &str| {
            let digest = format!("{:x}", md5::compute(s));
            format!("P{}", &digest[..7])
        };
        let mut id = make_id(alias);
        while self.ordered().any(|p| p.filament_id == id) {
            let time =
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
            id = make_id(&format!("{alias}{time}"));
        }
        id
    }
    pub fn by_alias<'a>(&'a self, alias: &'a str) -> impl Iterator<Item = &'a Preset> {
        self.ordered().filter(move |p| p.alias == alias)
    }
    pub(crate) fn insert_default_filament(&mut self) {
        self.default_filament.get_or_insert_with(|| Preset {
            name: DEFAULT_FILAMENT.into(),
            kind: Kind::Filament,
            vendor: None,
            alias: DEFAULT_FILAMENT.into(),
            renamed_from: vec![],
            filament_id: String::new(),
            setting_id: String::new(),
            description: String::new(),
            version: String::new(),
            config: Kind::Filament.defaults(),
            excluded_from: BTreeSet::new(),
        });
    }
    pub fn find(&self, name: &str) -> Option<&Preset> {
        if name == DEFAULT_FILAMENT && self.default_filament.is_some() {
            return self.default_filament.as_ref();
        }
        let mut current = name;
        for _ in 0..=self.renamed.len() {
            if let Some(p) = self.presets.get(current) {
                return Some(p);
            }
            current = self.renamed.get(current)?;
        }
        None
    }
    pub fn select(&mut self, name: &str, force: bool) -> Result<()> {
        let p = self.find(name).ok_or_else(|| format!("unknown preset {name}"))?;
        if force || self.edited.as_ref().is_none_or(|e| e.name != p.name) {
            self.edited = Some(p.clone())
        }
        Ok(())
    }
    pub fn selected(&self) -> Result<&Preset> {
        self.edited.as_ref().ok_or_else(|| "no preset selected".into())
    }
    /// Preset.cpp skips identity fields only for the unsaved-change decision.
    /// The comparison dialog still lists every differing option.
    pub fn current_is_dirty(&self) -> bool {
        self.dirty_options()
            .iter()
            .any(|key| !matches!(key.as_str(), "printer_settings_id" | "print_settings_id" | "filament_settings_id"))
    }
    pub fn dirty_options(&self) -> Vec<String> {
        self.edited
            .as_ref()
            .and_then(|e| {
                self.find(&e.name).map(|p| {
                    let mut keys = p.config.diff(&e.config);
                    for k in ["compatible_prints", "compatible_printers"] {
                        if p.config.has(k) != e.config.has(k) {
                            keys.push(k.into())
                        }
                    }
                    keys
                })
            })
            .unwrap_or_default()
    }
    /// `current_dirty_options(true)`: lists report each changed element as `key#index`.
    pub fn dirty_elements(&self) -> Vec<String> {
        let Some((now, saved)) = self.edited.as_ref().and_then(|e| Some((e, self.find(&e.name)?))) else {
            return vec![];
        };
        dirty_between(&now.config, &saved.config)
    }
    pub fn user_json(&self, p: &Preset, version: &str) -> Result<String> {
        Ok(self.delta(p)?.to_json(&p.name, "User", version)?)
    }
    pub(super) fn delta(&self, p: &Preset) -> Result<DynamicConfig> {
        let mut delta = DynamicConfig::default();
        if let Some(parent) = self.find(p.inherits()) {
            let cols = p.kind.columns();
            let mut keys = p.config.diff(&parent.config);
            keys.push(cols.variant.into());
            if p.kind != Kind::Filament {
                keys.push(cols.id.into())
            }
            for key in keys {
                let Some(src) = p.config.get(&key) else { continue };
                let stride = if cols.pairs.contains(&key.as_str()) { 2 } else { 1 };
                if src.nullable
                    && src.len().is_some_and(|n| n > 1)
                    && !is_filament_extruder_override_key(&key)
                    && (stride == 2 || cols.keys.contains(&key.as_str()))
                {
                    delta.get_or_create(&key).ok_or("missing variant option")?.set_with_nil(
                        src,
                        parent.config.get(&key).ok_or("missing parent option")?,
                        stride,
                    )?;
                } else {
                    delta.insert(&key, src.clone())
                }
            }
        } else {
            delta = p.config.clone();
            if !p.filament_id.is_empty() && p.inherits().is_empty() {
                delta.insert("filament_id", Value::String(p.filament_id.clone()))
            }
        }
        Ok(delta)
    }
    /// Where the files of a user preset are: parentless ones belong in base/, but may have been
    /// detached in place.
    pub fn user_folder(&self, dir: &Path, name: &str) -> PathBuf {
        let root = self.presets.get(name).is_none_or(|p| p.inherits().is_empty());
        let base = dir.join("base");
        let (first, second) = if root { (base, dir.to_owned()) } else { (dir.to_owned(), base) };
        let file = format!("{name}.json");
        if !first.join(&file).exists() && second.join(file).exists() { second } else { first }
    }
    /// Save relative to a type directory, placing parentless profiles in base/. Taking the name of
    /// another user preset replaces it by one made afresh, which keeps its cloud profile.
    pub fn save_current_preset(&mut self, dir: &Path, name: &str, version: &str, detach: bool) -> Result<()> {
        let p = self.selected()?;
        let same = name == p.name;
        let root = detach || p.inherits().is_empty() && (same || self.embedded.contains_key(&p.name));
        let fresh = if root { dir.join("base") } else { dir.to_owned() };
        if !self.presets.contains_key(name) {
            return self.save_as(&fresh, name, version, detach);
        }
        let old = self.user_folder(dir, name);
        if same {
            // A preset without a parent hands its new values to the presets made from it.
            let children = self
                .presets
                .values()
                .filter(|c| root && c.vendor.is_none() && c.inherits() == name && !self.embedded.contains_key(&c.name))
                .map(|c| Ok((c.name.clone(), self.delta(c)?)))
                .collect::<Result<Vec<_>>>()?;
            self.save_as(&old, name, version, detach)?;
            for (child, delta) in children {
                let kind = self.presets[&child].kind;
                let config = self.resolve(kind, child.clone(), delta, String::new())?.config;
                if let Some(p) = self.presets.get_mut(&child) {
                    p.config = config;
                }
            }
            return Ok(());
        }
        let info = old.join(format!("{name}.info"));
        let cloud = fs::read_to_string(&info).unwrap_or_default();
        self.save_as(&fresh, name, version, detach)?;
        if old != fresh {
            for path in [old.join(format!("{name}.json")), info] {
                if path.try_exists()? {
                    fs::remove_file(path)?;
                }
            }
        }
        if !cloud.is_empty() {
            let base = self.find(self.presets[name].inherits()).map_or("", |p| p.setting_id.as_str());
            set_info(&fresh.join(format!("{name}.info")), &cloud, "base_id", base)?;
        }
        Ok(())
    }
    /// Record what the next cloud synchronization has to do with a user preset.
    pub fn mark_sync(&self, dir: &Path, name: &str, what: &str) -> Result<()> {
        let path = self.user_folder(dir, name).join(format!("{name}.info"));
        set_info(&path, &fs::read_to_string(&path)?, "sync_info", what)
    }
    /// Keep the edited preset in the open project instead of the user folder.
    pub fn save_in_project(&mut self, name: &str, version: &str, detach: bool) -> Result<()> {
        if !valid_name(name) || self.presets.contains_key(name) && !self.embedded.contains_key(name) {
            return Err("invalid or protected preset name".into());
        }
        let p = Preset { version: version.into(), ..self.derive(name, detach)? };
        self.embedded.entry(name.into()).or_insert_with(|| version.into());
        self.presets.insert(name.into(), p.clone());
        self.edited = Some(p);
        Ok(())
    }
    /// The edited preset under a name of the user's own.
    fn derive(&self, name: &str, detach: bool) -> Result<Preset> {
        let mut p = self.selected()?.clone();
        let parent = if detach {
            String::new()
        } else if p.vendor.is_some()
            || (p.name != name && p.inherits().is_empty() && !self.embedded.contains_key(&p.name))
        {
            p.name.clone()
        } else {
            p.inherits().to_owned()
        };
        p.config.insert("inherits", Value::String(parent));
        p.vendor = None;
        p.set_user_name(name);
        p.renamed_from.clear();
        p.setting_id = self.presets.get(name).map(|p| p.setting_id.clone()).unwrap_or_default();
        p.excluded_from.clear();
        Ok(p)
    }

    /// Save into an explicit destination directory.
    pub fn save_as(&mut self, dir: &Path, name: &str, version: &str, detach: bool) -> Result<()> {
        if !valid_name(name) || self.embedded.contains_key(name) || self.find(name).is_some_and(|p| p.vendor.is_some())
        {
            return Err("invalid or protected preset name".into());
        }
        let p = Preset { version: version.into(), ..self.derive(name, detach)? };
        let path = dir.join(format!("{name}.json"));
        let info = path.with_extension("info");
        let base_id = self.find(p.inherits()).map_or("", |parent| parent.setting_id.as_str());
        let metadata = local_info(&p.setting_id, base_id);
        write_atomic(&path, self.user_json(&p, version)?.as_bytes())?;
        // Keep existing sync metadata intact when editing a local copy.
        if !info.try_exists()? {
            write_atomic(&info, metadata.as_bytes())?;
        } else if !p.setting_id.is_empty() {
            let previous = fs::read_to_string(&info)?;
            if previous.lines().any(|line| {
                line.split_once('=').is_some_and(|(key, value)| key.trim() == "user_id" && !value.trim().is_empty())
            }) {
                set_info(&info, &previous, "sync_info", "update")?;
            }
        }
        self.presets.insert(name.into(), p.clone());
        self.edited = Some(p);
        Ok(())
    }
    pub fn parse_user(&self, kind: Kind, bytes: &[u8], ctx: &mut SubstitutionContext) -> Result<Preset> {
        let mut delta = DynamicConfig::default();
        let h = delta.load_json(bytes, ctx, true)?;
        let name = h.get("name").filter(|n| valid_name(n)).ok_or("invalid preset name")?.clone();
        let version = h.get("version").and_then(|s| profile_version(s)).ok_or("invalid version")?;
        let mut p = self.resolve(kind, name, delta, h.get("filament_id").cloned().unwrap_or_default())?;
        p.description = h.get("description").cloned().unwrap_or_default();
        p.version = version;
        Ok(p)
    }
    pub(super) fn resolve(
        &self,
        kind: Kind,
        name: String,
        mut delta: DynamicConfig,
        mut filament_id: String,
    ) -> Result<Preset> {
        let mut config = kind.defaults();
        if let Some(parent) = delta.string("inherits").filter(|s| !s.is_empty()) {
            let p =
                self.find_parent(parent).ok_or_else(|| format!("can not find parent {parent} for config {name}!"))?;
            config = p.config.clone();
            filament_id = p.filament_id.clone();
            delta.insert("inherits", Value::String(p.name.clone()));
            if kind == Kind::Machine {
                let nozzles = |c: &DynamicConfig| c.floats("nozzle_diameter").map_or(0, <[f64]>::len);
                if nozzles(&config) > 0 && nozzles(&delta) > nozzles(&config) {
                    config.set_num_extruders(nozzles(&delta))?;
                }
            }
            extend(&mut delta, &DynamicConfig::default())?;
            config.update_diff_values_to_child_config(&delta, kind.columns())?;
        } else {
            config.apply_only(&delta, kind.keys().filter(|k| delta.has(k)), false)?;
            extend(&mut config, &kind.defaults())?;
        }
        normalize(&mut config)?;
        Ok(Preset {
            alias: user_alias(kind, &name, &config),
            name,
            kind,
            vendor: None,
            renamed_from: vec![],
            filament_id,
            setting_id: String::new(),
            description: String::new(),
            version: String::new(),
            config,
            excluded_from: BTreeSet::new(),
        })
    }
    pub fn load_user(&mut self, kind: Kind, path: &Path, ctx: &mut SubstitutionContext) -> Result<()> {
        let mut p = self.parse_user(kind, &fs::read(path)?, ctx)?;
        p.read_info(path);
        if self.embedded.contains_key(&p.name) || self.find(&p.name).is_some_and(|p| p.vendor.is_some()) {
            return Err("protected system preset".into());
        }
        self.presets.insert(p.name.clone(), p);
        Ok(())
    }
    fn check_user(&self, name: &str) -> Result<()> {
        if !valid_name(name)
            || self.embedded.contains_key(name)
            || self.presets.get(name).is_none_or(|p| p.vendor.is_some())
            || self.presets.values().any(|p| p.inherits() == name)
        {
            return Err("unknown, protected or referenced preset".into());
        }
        Ok(())
    }
    /// The presets of a user that fit no other printer. One that a remaining preset inherits from is left out.
    pub fn user_presets_for_printer(&self, printer: &str) -> Vec<&Preset> {
        let own = |p: &&Preset| {
            let names = p.config.strings("compatible_printers").unwrap_or_default();
            p.vendor.is_none() && !names.is_empty() && names.iter().all(|name| name == printer)
        };
        let mut found: Vec<_> = self.ordered().filter(own).collect();
        loop {
            let kept = self.ordered().filter(|p| !p.inherits().is_empty() && !found.iter().any(|f| f.name == p.name));
            let parents: BTreeSet<_> = kept.map(Preset::inherits).collect();
            let before = found.len();
            found.retain(|p| !parents.contains(p.name.as_str()));
            if found.len() == before {
                return found;
            }
        }
    }
    /// Project presets have no files or sync metadata on disk.
    pub fn delete_from_project(&mut self, name: &str) -> Result<()> {
        if !self.is_embedded(name) || self.presets.values().any(|p| p.inherits() == name) {
            return Err("unknown, protected or referenced preset".into());
        }
        self.embedded.remove(name);
        self.remove_entry(name);
        Ok(())
    }
    pub fn delete(&mut self, dir: &Path, name: &str) -> Result<()> {
        self.check_user(name)?;
        let info = dir.join(format!("{name}.info"));
        fs::remove_file(dir.join(format!("{name}.json")))?;
        if info.try_exists()? {
            if self.presets[name].setting_id.is_empty() {
                fs::remove_file(info)?;
            } else {
                let data = fs::read_to_string(&info)?;
                let mut lines = String::from("sync_info = delete\n");
                for line in data.lines().filter(|line| !line.starts_with("sync_info")) {
                    lines.push_str(line);
                    lines.push('\n');
                }
                write_atomic(&info, lines.as_bytes())?;
            }
        }
        self.remove_entry(name);
        Ok(())
    }
    fn remove_entry(&mut self, name: &str) {
        self.presets.remove(name);
        if self.edited.as_ref().is_some_and(|p| p.name == name) {
            let next = self.ordered().next().cloned();
            self.edited = next;
        }
    }
    pub fn rename(&mut self, dir: &Path, old: &str, new: &str, version: &str) -> Result<()> {
        self.check_user(old)?;
        let path = dir.join(format!("{new}.json"));
        let old_info = dir.join(format!("{old}.info"));
        let new_info = path.with_extension("info");
        if !valid_name(new) || self.find(new).is_some() || path.try_exists()? || new_info.try_exists()? {
            return Err("invalid or duplicate preset name".into());
        }
        let move_info = old_info.try_exists()?;
        let mut p = self.presets[old].clone();
        p.set_user_name(new);
        write_atomic(&path, self.user_json(&p, version)?.as_bytes())?;
        if move_info && let Err(e) = fs::rename(&old_info, &new_info) {
            let _ = fs::remove_file(path);
            return Err(e.into());
        }
        if let Err(e) = fs::remove_file(dir.join(format!("{old}.json"))) {
            if move_info {
                let _ = fs::rename(new_info, old_info);
            }
            let _ = fs::remove_file(path);
            return Err(e.into());
        }
        self.presets.remove(old);
        self.presets.insert(new.into(), p);
        if let Some(e) = self.edited.as_mut().filter(|e| e.name == old) {
            e.set_user_name(new);
        }
        Ok(())
    }
    pub fn replacement(&self, printer: &Preset, process: Option<&Preset>, preferred: &str) -> Option<&Preset> {
        self.preferred_replacement(printer, process, &[preferred], |_| true)
    }

    pub(super) fn preferred_replacement(
        &self,
        printer: &Preset,
        process: Option<&Preset>,
        preferred: &[&str],
        visible: impl Fn(&Preset) -> bool,
    ) -> Option<&Preset> {
        let compatible = |p: &Preset| p.compatible_with(printer) && process.is_none_or(|s| p.compatible_with(s));
        // The selected preset stays, also when the user has hidden it.
        let old = self.edited.as_ref();
        old.filter(|p| compatible(p) && p.name != DEFAULT_FILAMENT).or_else(|| {
            self.ordered()
                .filter(|p| visible(p) && compatible(p))
                .min_by_key(|p| -Self::match_quality(old, p, preferred, true))
        })
    }

    pub(super) fn match_quality(old: Option<&Preset>, p: &Preset, preferred: &[&str], editor: bool) -> i32 {
        if old.is_some_and(|o| !o.alias.is_empty() && o.alias == p.alias) {
            return i32::MAX;
        }
        let similar = match p.kind {
            Kind::Process => old
                .and_then(|o| o.config.float("layer_height"))
                .is_some_and(|h| h > 0. && (p.config.float("layer_height").unwrap_or_default() - h).abs() < 0.0005),
            Kind::Filament => {
                let material = old.map_or(if editor { "PLA" } else { "" }, |o| o.config.first_filament_type());
                !material.is_empty() && p.config.first_filament_type() == material
            }
            _ => false,
        };
        // PreferedFilamentsProfileMatch already filtered for visibility.
        let visible_bonus = i32::from(!(p.kind == Kind::Filament && editor));
        (1 + visible_bonus + i32::from(preferred.contains(&p.name.as_str()))) * if similar { 10 } else { 1 }
    }
}

/// `deep_diff`: the settings that differ, a list by its elements as `key#index`.
pub fn dirty_between(now: &DynamicConfig, saved: &DynamicConfig) -> Vec<String> {
    let keys: BTreeSet<_> = now.keys().chain(saved.keys()).collect();
    let mut out = vec![];
    for key in keys {
        let (a, b) = (now.get(key), saved.get(key));
        let Some(some) = a.or(b) else { continue };
        if a.zip(b).is_some_and(|(a, b)| a.equals(b).unwrap_or(false) || key == "default_filament_profile") {
            continue;
        }
        let def = now.def().get(key);
        let whole = matches!(
            key,
            "printable_area"
                | "bed_exclude_area"
                | "compatible_prints"
                | "compatible_printers"
                | "thumbnails"
                | "wrapping_exclude_area"
        ) || def.is_some_and(|d| d.gui_flags == "serialized" || d.gui_type == GuiType::PluginPicker);
        let items = |o: Option<&ConfigOption>| o.and_then(|o| o.serialize_items().ok()).unwrap_or_default();
        if whole || !some.is_vector() {
            out.push(key.into());
        } else if a.is_some() && b.is_some() {
            let (a, b) = (items(a), items(b));
            out.extend((0..a.len()).filter(|&i| b.get(i) != Some(&a[i])).map(|i| format!("{key}#{i}")));
        } else {
            out.extend((0..some.len().unwrap_or(0)).map(|i| format!("{key}#{i}")));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn user_edits_and_detachment() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("presets-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
        let mut c = PresetCollection::default();
        let mut p = c.parse_user(Kind::Process, br#"{"name":"Base","version":"2.5.5","wall_loops":"4"}"#, &mut ctx)?;
        p.vendor = Some("V".into());
        c.presets.insert("Base".into(), p);
        c.renamed.insert("Old".into(), "Base".into());
        c.select("Old", true)?;
        c.edited.as_mut().unwrap().config.insert("wall_loops", Value::Int(8));
        assert_eq!(c.dirty_options(), ["wall_loops"]);
        c.save_as(&dir, "Copy", "2.5.5", false)?;
        c.load_user(Kind::Process, &dir.join("Copy.json"), &mut ctx)?;
        c.select("Copy", true)?;
        assert_eq!(c.selected()?.config.int("wall_loops"), Some(8));
        assert_eq!(c.selected()?.inherits(), "Base");
        c.rename(&dir, "Copy", "New", "2.5.5")?;
        assert!(dir.join("New.info").exists());
        assert!(!dir.join("Copy.info").exists());
        c.save_as(&dir, "Loose", "2.5.5", true)?;
        c.load_user(Kind::Process, &dir.join("Loose.json"), &mut ctx)?;
        assert_eq!(c.presets["Loose"].inherits(), "");
        assert_eq!(c.presets["Loose"].config.int("wall_loops"), Some(8));
        // A child follows its parentless parent; replacing a preset keeps its cloud profile.
        c.save_current_preset(&dir, "Child", "2.5.5", false)?;
        assert_eq!(c.selected()?.inherits(), "Loose");
        c.edited.as_mut().unwrap().config.insert("top_shell_layers", Value::Int(9));
        c.save_current_preset(&dir, "Child", "2.5.5", false)?;
        c.select("Loose", true)?;
        c.edited.as_mut().unwrap().config.insert("wall_loops", Value::Int(11));
        c.save_current_preset(&dir, "Loose", "2.5.5", false)?;
        assert_eq!(c.presets["Child"].config.int("wall_loops"), Some(11));
        assert_eq!(c.presets["Child"].config.int("top_shell_layers"), Some(9));
        assert!(dir.join("Loose.json").exists() && !dir.join("base/Loose.json").exists());
        let info = "sync_info = \nuser_id = u\nsetting_id = S1\nbase_id = B\nupdated_time = 7\n";
        write_atomic(&dir.join("Child.info"), info.as_bytes())?;
        c.presets.get_mut("Child").unwrap().setting_id = "S1".into();
        c.select("Loose", true)?;
        c.save_current_preset(&dir, "Child", "2.5.5", true)?;
        assert!(!dir.join("Child.json").exists() && !dir.join("Child.info").exists());
        c.mark_sync(&dir, "Child", "update")?;
        assert_eq!(
            fs::read_to_string(dir.join("base/Child.info"))?,
            "sync_info = update\nuser_id = u\nsetting_id = S1\nbase_id = \nupdated_time = 7\n"
        );
        assert_eq!((c.selected()?.inherits(), &*c.selected()?.setting_id), ("", "S1"));
        // A project preset writes nothing and is not the parent of its copies.
        c.save_in_project("Inside", "2.5.5", true)?;
        assert!(c.is_embedded("Inside") && !dir.join("base/Inside.json").exists());
        assert!(c.save_in_project("Loose", "2.5.5", false).is_err());
        c.save_current_preset(&dir, "Outside", "2.5.5", false)?;
        assert_eq!(c.selected()?.inherits(), "");
        c.delete(&dir.join("base"), "Outside")?;
        fs::remove_dir_all(dir.join("base"))?;
        c.delete(&dir, "New")?;
        c.delete(&dir, "Loose")?;
        assert!(c.delete(&dir, "Base").is_err());
        fs::remove_dir(dir)?;
        Ok(())
    }
}
