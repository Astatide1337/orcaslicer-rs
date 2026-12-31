//! Presets that users saved in the data directory (PresetBundle::load_user_presets).
use super::*;
use crate::collection::{local_info, write_atomic};

/// `Generic NAME @System` for the name of a generic filament of any vendor.
fn library_name(name: &str) -> Option<String> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    name.match_indices("Generic").find_map(|(at, found)| {
        let before = &name[..at];
        let run = &before[before.trim_end_matches(word).len()..];
        if !run.is_empty() && (run.len() < 2 || !run.ends_with('_')) {
            return None;
        }
        let rest = &name[at + found.len()..];
        let material = rest.split('@').next()?;
        let trimmed = material.trim_matches(|c: char| c.is_ascii_whitespace());
        (material.starts_with(|c: char| c.is_ascii_whitespace()) && !trimmed.is_empty())
            .then(|| format!("Generic {trimmed} @System"))
    })
}

impl PresetCollection {
    /// `find_preset2`: a generic filament that is missing falls back to the one of the library.
    pub fn find_parent(&self, name: &str) -> Option<&Preset> {
        self.find(name).or_else(|| self.find(&library_name(name)?))
    }

    /// The system preset that the chosen preset is or comes from (`get_selected_preset_parent`).
    pub fn selected_parent(&self) -> Option<&Preset> {
        let chosen = self.find(&self.edited.as_ref()?.name)?;
        if chosen.vendor.is_some() { Some(chosen) } else { self.find_parent(chosen.inherits()) }
    }

    fn read_user(&mut self, kind: Kind, path: &Path, name: &str, ctx: &mut SubstitutionContext) -> Result<Preset> {
        let bytes = fs::read(path)?;
        let mut preset = self.parse_user(kind, &bytes, ctx)?;
        preset.read_info(path);
        name.clone_into(&mut preset.name);
        let config = &mut preset.config;
        if !config.string("inherits").unwrap_or_default().is_empty() {
            let count = config.strings("printer_extruder_variant").map_or(0, <[_]>::len);
            for (keys, len) in [(PRINTER_OPTIONS_WITH_VARIANT_1, count), (PRINTER_OPTIONS_WITH_VARIANT_2, count * 2)] {
                for key in keys {
                    if let Some(option) = config.get_mut(key).filter(|o| o.len().is_some_and(|n| n > 0 && n < len)) {
                        option.resize(len, None)?;
                    }
                }
            }
        } else if kind == Kind::Filament
            && !name.contains('/') // not from a bundle
            && let Some(Value::Strings(printers)) = config.get_or_create("compatible_printers").map(|o| &mut o.value)
            && printers.is_empty()
            && let Some((_, printer)) = name.split_once('@').filter(|(_, printer)| !printer.is_empty())
        {
            printers.push(printer.into());
            let head: serde_json::Value = serde_json::from_slice(&bytes)?;
            self.completed.push((
                name.into(),
                path.to_owned(),
                profile_version(field(&head, "version")).unwrap_or_default(),
            ));
        }
        let known: BTreeSet<_> = kind.keys().collect();
        let unknown: Vec<_> = config.iter().map(|(k, _)| k).filter(|k| !known.contains(k)).map(String::from).collect();
        unknown.iter().for_each(|k| _ = config.remove(k));
        Ok(preset)
    }

    /// Loads every preset of a folder. One that names a missing parent waits until the others are loaded.
    fn load_folder(
        &mut self,
        kind: Kind,
        dir: &Path,
        prefix: &str,
        ctx: &mut SubstitutionContext,
    ) -> Result<Vec<String>> {
        let mut errors = vec![];
        if dir.join("base").exists() {
            errors = self.load_folder(kind, &dir.join("base"), prefix, ctx)?;
        }
        if !dir.exists() {
            return Ok(errors);
        }
        let mut waiting = vec![];
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            let is_json = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json"));
            let Some(name) = path.file_stem().and_then(|s| s.to_str()).filter(|_| is_json).map(String::from) else {
                continue;
            };
            let name = format!("{prefix}{name}");
            if self.find(&name).is_none() {
                waiting.push((path, name));
            }
        }
        waiting.sort();
        while !waiting.is_empty() {
            let (mut loaded, mut later, mut failed) = (vec![], vec![], vec![]);
            for (path, name) in std::mem::take(&mut waiting) {
                match self.read_user(kind, &path, &name, ctx) {
                    Ok(preset) => loaded.push(preset),
                    Err(e) if e.to_string().starts_with("can not find parent") => {
                        failed.push(format!("{}: {e}", path.display()));
                        later.push((path, name));
                    }
                    Err(e) => errors.push(format!("{}: {e}", path.display())),
                }
            }
            if loaded.is_empty() {
                errors.append(&mut failed);
                break;
            }
            self.presets.extend(loaded.into_iter().map(|p| (p.name.clone(), p)));
            waiting = later;
        }
        Ok(errors)
    }
}

impl PresetBundle {
    /// Loads the presets of a user, and returns what was wrong with those left out.
    pub fn load_user_folder(&mut self, dir: &Path, ctx: &mut SubstitutionContext) -> Result<Vec<String>> {
        let mut errors = vec![];
        let mut roots = vec![];
        for source in ["_local", "_subscribed"] {
            let parent = dir.join(source);
            if !parent.try_exists()? {
                continue;
            }
            for entry in fs::read_dir(parent)? {
                let entry = entry?;
                if !entry.file_type()?.is_dir() {
                    continue;
                }
                let path = entry.path();
                let metadata = path.join("bundle_metadata.json");
                if !metadata.try_exists()? {
                    continue;
                }
                match read(&metadata) {
                    Ok(m) if valid_name(field(&m, "id")) => {
                        roots.push((path, format!("{source}/{}/", field(&m, "id"))))
                    }
                    _ => errors.push(format!("invalid bundle metadata {}", metadata.display())),
                }
            }
        }
        roots.sort();
        roots.push((dir.to_owned(), String::new()));
        for (root, prefix) in roots {
            for kind in [Kind::Process, Kind::Filament, Kind::Machine] {
                errors.append(&mut self.collection_mut(kind).load_folder(
                    kind,
                    &root.join(kind.name()),
                    &prefix,
                    ctx,
                )?);
            }
        }
        Ok(errors)
    }

    /// Writes the presets that got a compatible printer from their name while loading.
    pub fn save_completed(&mut self) -> Result<()> {
        let filaments = &mut self.filaments;
        for (name, path, version) in std::mem::take(&mut filaments.completed) {
            if let Some(preset) = filaments.presets.get(&name) {
                write_atomic(&path, filaments.user_json(preset, &version)?.as_bytes())?;
                let info = path.with_extension("info");
                if !info.try_exists()? {
                    write_atomic(&info, local_info(&preset.setting_id, "").as_bytes())?;
                }
            }
        }
        Ok(())
    }

    /// Replaces old names of printers and processes in the lists of what a preset is compatible with.
    pub fn normalize_compatible_presets(&mut self) {
        let mut new_names = vec![];
        for (kind, key, target) in [
            (Kind::Process, "compatible_printers", Kind::Machine),
            (Kind::Filament, "compatible_printers", Kind::Machine),
            (Kind::Filament, "compatible_prints", Kind::Process),
        ] {
            let target = self.collection(target);
            for preset in self.collection(kind).presets.values() {
                for (i, old) in preset.config.strings(key).unwrap_or_default().iter().enumerate() {
                    if let Some(found) = target.find(old).filter(|p| !old.is_empty() && p.name != *old) {
                        new_names.push((kind, key, preset.name.clone(), i, found.name.clone()));
                    }
                }
            }
        }
        for (kind, key, preset, i, name) in new_names {
            let preset = self.collection_mut(kind).presets.get_mut(&preset).expect("the preset was just read");
            if let Some(Value::Strings(names)) = preset.config.get_mut(key).map(|o| &mut o.value) {
                names[i] = name;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_filaments_fall_back_to_the_library() {
        let known = [
            ("Creality Generic PLA @K1", Some("Generic PLA @System")),
            ("My_Generic PETG HF", Some("Generic PETG HF @System")),
            ("Generic  ABS ", Some("Generic ABS @System")),
            ("_Generic PLA", None),
            ("SuperGeneric PLA", None),
            ("GenericPLA", None),
            ("Generic @K1", None),
        ];
        for (name, expected) in known {
            assert_eq!(library_name(name).as_deref(), expected, "{name}");
        }
    }
}
