//! Project-only profiles (PresetCollection::load_project_embedded_presets).
use super::*;
use orca_project::{EmbeddedPreset, PresetKind};

const KINDS: [(Kind, PresetKind); 3] = [
    (Kind::Process, PresetKind::Process),
    (Kind::Filament, PresetKind::Filament),
    (Kind::Machine, PresetKind::Machine),
];

impl PresetBundle {
    /// Preview the selections New Project will use without removing embedded
    /// presets from the project that may still need to be saved or kept open.
    pub fn after_project_reset(&self) -> Option<Self> {
        if Kind::ALL.into_iter().all(|kind| self.collection(kind).embedded.is_empty()) {
            return None;
        }
        let mut preview = Self {
            printers: self.printers.clone(),
            prints: self.prints.clone(),
            filaments: self.filaments.clone(),
            filament_names: self.filament_names.clone(),
            extruder_ams_count: self.extruder_ams_count.clone(),
            project_config: self.project_config.clone(),
            ..Self::default()
        };
        preview.reset_project_embedded_presets();
        Some(preview)
    }

    /// Resolve each group against installed profiles only. A project cannot replace
    /// a local profile or introduce a parentless machine or process.
    pub fn load_project_embedded_presets(&mut self, items: &[EmbeddedPreset]) -> Result<()> {
        for (kind, source) in KINDS {
            let coll = self.collection_mut(kind);
            let mut loaded = BTreeMap::new();
            for item in items.iter().filter(|p| p.kind == source) {
                if coll.find(&item.name).is_some() {
                    continue;
                }
                let parent = item.config.string("inherits").unwrap_or_default();
                let published =
                    parent.is_empty() && kind == Kind::Filament && item.config.has("filament_extruder_variant");
                if !published && coll.find_parent(parent).is_none() {
                    continue;
                }
                let mut p = coll.resolve(kind, item.name.clone(), item.config.clone(), String::new())?;
                let keys: BTreeSet<_> = kind.keys().collect();
                let invalid: Vec<_> =
                    p.config.iter().filter(|(k, _)| !keys.contains(k)).map(|(k, _)| k.to_owned()).collect();
                for k in invalid {
                    p.config.remove(&k);
                }
                loaded.insert(item.name.clone(), (item.version.clone(), p));
            }
            for (name, (version, p)) in loaded {
                coll.embedded.insert(name.clone(), version);
                coll.presets.insert(name, p);
            }
        }
        self.normalize_compatible_presets();
        Ok(())
    }

    /// Preserve already resolved profiles when rebuilding installed presets.
    /// Importing archive deltas would discard detached profiles and profiles
    /// whose parent is unavailable after changing the installed printers.
    pub fn restore_project_presets(&mut self, previous: &Self) -> Result<()> {
        for (kind, _) in KINDS {
            let old = previous.collection(kind);
            let new = self.collection_mut(kind);
            for (name, version) in &old.embedded {
                let preset = old.presets.get(name).ok_or("Missing project preset")?;
                if new.presets.contains_key(name) {
                    return Err(format!("Installed preset conflicts with project preset: {name}").into());
                }
                new.presets.insert(name.clone(), preset.clone());
                new.embedded.insert(name.clone(), version.clone());
            }
        }
        Ok(())
    }

    pub fn project_embedded_presets(&self) -> Result<Vec<EmbeddedPreset>> {
        let mut items = vec![];
        for (kind, source) in KINDS {
            let coll = self.collection(kind);
            for p in coll.ordered() {
                if let Some(version) = coll.embedded.get(&p.name) {
                    items.push(EmbeddedPreset {
                        kind: source,
                        name: p.name.clone(),
                        version: version.clone(),
                        config: if p.inherits().is_empty() { p.config.clone() } else { coll.delta(p)? },
                    });
                }
            }
        }
        Ok(items)
    }

    pub fn reset_project_embedded_presets(&mut self) {
        for kind in Kind::ALL {
            let c = self.collection_mut(kind);
            let selected =
                c.edited.as_ref().filter(|p| c.embedded.contains_key(&p.name)).map(|p| p.inherits().to_owned());
            for name in std::mem::take(&mut c.embedded).keys() {
                c.presets.remove(name);
            }
            if let Some(parent) = selected {
                c.edited = c.find(&parent).or_else(|| c.ordered().next()).cloned();
            }
        }
        let preferred = self
            .printers
            .edited
            .as_ref()
            .and_then(|p| p.config.strings("default_filament_profile")?.first())
            .and_then(|name| self.filaments.find(name))
            .or_else(|| self.filaments.ordered().next());
        for name in &mut self.filament_names {
            if self.filaments.find(name).is_none() {
                *name = preferred.map(|p| p.name.clone()).unwrap_or_default();
            }
        }
    }
}

#[test]
fn project_round_trip_and_reset() -> Result<()> {
    use orca_project::{LoadStrategy, Project, SaveStrategy, load_bbs_3mf, store_bbs_3mf};
    let mut b = PresetBundle::default();
    let mut ctx = SubstitutionContext::new(orca_config::SubstitutionRule::Enable);
    let base = b.prints.parse_user(
        Kind::Process,
        br#"{"version":"2.5.5","name":"Base","print_settings_id":"Base","wall_loops":"6"}"#,
        &mut ctx,
    )?;
    b.prints.presets.insert(base.name.clone(), base);
    let mut config = DynamicConfig::default();
    config.insert("inherits", Value::String("Base".into()));
    config.insert("print_settings_id", Value::String("Child".into()));
    config.insert("layer_height", Value::Float(0.25));
    let item = EmbeddedPreset { name: "Child".into(), kind: PresetKind::Process, version: "2.5.5".into(), config };
    b.load_project_embedded_presets(&[item])?;
    let project = Project { presets: b.project_embedded_presets()?, ..Default::default() };
    let file = std::env::temp_dir().join(format!("{}.3mf", Uuid::new_v4()));
    fs::write(&file, store_bbs_3mf(&project, SaveStrategy::default())?)?;
    let loaded = load_bbs_3mf(&file, LoadStrategy::LOAD_CONFIG);
    fs::remove_file(file)?;
    b.reset_project_embedded_presets();
    assert!(b.prints.find("Child").is_none());
    b.load_project_embedded_presets(&loaded?.presets)?;
    b.prints.select("Child", true)?;
    let child = b.prints.selected()?;
    assert_eq!(child.inherits(), "Base");
    assert_eq!(child.config.int("wall_loops"), Some(6));
    assert_eq!(child.config.float("layer_height"), Some(0.25));
    b.reset_project_embedded_presets();
    assert_eq!(b.prints.selected()?.name, "Base");
    Ok(())
}
