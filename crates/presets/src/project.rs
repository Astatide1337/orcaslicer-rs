//! Project-only profiles (PresetCollection::load_project_embedded_presets).
use super::*;
use orca_project::{EmbeddedPreset, PresetKind};

const KINDS: [(Kind, PresetKind); 3] = [
    (Kind::Process, PresetKind::Process),
    (Kind::Filament, PresetKind::Filament),
    (Kind::Machine, PresetKind::Machine),
];

// A project serializes machine limit vectors at the export precision and
// formats the thumbnail list for display. Neither is a preset edit.
fn same_saved_machine_value(key: &str, project: &DynamicConfig, base: &DynamicConfig) -> bool {
    match key {
        "machine_max_junction_deviation" => project
            .get(key)
            .zip(base.get(key))
            .is_some_and(|(a, b)| a.serialize().ok().zip(b.serialize().ok()).is_some_and(|(a, b)| a == b)),
        "thumbnails" => project.string(key).zip(base.string(key)).is_some_and(|(a, b)| {
            use orca_config::thumbnails::parse_list;
            parse_list(a, "PNG") == parse_list(b, "PNG")
        }),
        _ => false,
    }
}

impl PresetBundle {
    /// Preset::load_external_config takes new local machine defaults where a
    /// project declares which settings it customized. How the printer is reached is never taken from a project.
    pub fn load_project_config(&mut self, config: &mut DynamicConfig, saved: &DynamicConfig) -> Result<()> {
        Self::remove_host_settings(config);
        if let Some(machine) = saved.string("printer_settings_id").and_then(|name| self.printers.find(name)) {
            let count = saved.floats("filament_diameter").map_or(1, <[f64]>::len);
            let group = |key: &str| saved.strings(key).and_then(|v| v.get(count + 1)).map(String::as_str);
            let mut keys = Vec::new();
            if let Some(serialized) = group("different_settings_to_system") {
                orca_config::escape::unescape_strings(serialized, &mut keys);
            }
            let parent = group("inherits_group").filter(|name| !name.is_empty());
            let base = parent
                .and_then(|name| self.printers.find(name))
                .or_else(|| (parent.is_none() && machine.vendor.is_some()).then_some(machine));
            if let Some(base) = base {
                if !keys.is_empty() {
                    let keys: Vec<_> = keys.iter().map(String::as_str).collect();
                    let options: Vec<_> = Kind::Machine
                        .keys()
                        .filter(|key| {
                            !matches!(
                                *key,
                                "print_host"
                                    | "print_host_webui"
                                    | "printhost_apikey"
                                    | "printhost_cafile"
                                    | "printhost_user"
                                    | "printhost_password"
                                    | "printhost_port"
                            )
                        })
                        .collect();
                    config.update_non_diff_values_to_base_config(
                        &base.config,
                        &options,
                        &keys,
                        Kind::Machine.columns(),
                    )?;
                }
                for (key, value) in base.config.iter() {
                    if (!saved.has(key) || same_saved_machine_value(key, config, &base.config))
                        && key != "inherits"
                        && !key.starts_with("printhost_")
                        && !matches!(key, "print_host" | "print_host_webui")
                    {
                        config.insert(key, value.clone());
                    }
                }
            }
        }
        self.load_config(config)
    }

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
                // The address in the file would otherwise get the parent's key: the original lets it.
                let mut own = item.config.clone();
                Self::remove_host_settings(&mut own);
                let mut p = coll.resolve(kind, item.name.clone(), own, String::new())?;
                let keys: BTreeSet<_> = kind.keys().collect();
                let invalid: Vec<_> =
                    p.config.iter().filter(|(k, _)| !keys.contains(k)).map(|(k, _)| k.to_owned()).collect();
                for k in invalid {
                    p.config.remove(&k);
                }
                p.version.clone_from(&item.version);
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

#[test]
fn project_round_trip_does_not_dirty_x1_carbon_machine() -> Result<()> {
    use orca_config::Value;
    let mut bundle = PresetBundle::default();
    let mut installed = DynamicConfig::full_print_config();
    installed.insert("printer_settings_id", Value::String("Bambu Lab X1 Carbon 0.4 nozzle".into()));
    installed.insert("machine_max_junction_deviation", Value::Floats(vec![0.01_f32.into(); 4]));
    installed.insert("thumbnails", Value::String("48x48/PNG,300x300/PNG".into()));
    bundle.load_config(&installed)?;
    bundle.printers.presets.get_mut("Bambu Lab X1 Carbon 0.4 nozzle").unwrap().vendor = Some("BBL".into());
    let mut saved = installed;
    saved.insert("machine_max_junction_deviation", Value::Floats(vec![0.01; 4]));
    saved.insert("thumbnails", Value::String("48x48/PNG, 300x300/PNG".into()));
    let mut effective = saved.clone();
    bundle.load_project_config(&mut effective, &saved)?;
    assert!(!bundle.printers.current_is_dirty());
    saved.insert("thumbnails", Value::String("64x64/PNG, 300x300/PNG".into()));
    let mut effective = saved.clone();
    bundle.load_project_config(&mut effective, &saved)?;
    assert_eq!(bundle.printers.dirty_options(), ["thumbnails"]);
    Ok(())
}

#[test]
fn project_machine_uses_installed_defaults_for_unmodified_options() -> Result<()> {
    let mut bundle = PresetBundle::default();
    let mut installed = DynamicConfig::full_print_config();
    installed.insert("printer_settings_id", Value::String("Machine".into()));
    installed.insert("machine_start_gcode", Value::String("; installed profile".into()));
    bundle.load_config(&installed)?;
    bundle.printers.presets.get_mut("Machine").unwrap().vendor = Some("Vendor".into());

    let mut saved = installed.clone();
    saved.insert("machine_start_gcode", Value::String("; old profile default".into()));
    saved.insert(
        "different_settings_to_system",
        Value::Strings(vec!["".into(), "".into(), "printer_settings_id".into()]),
    );
    let mut effective = saved.clone();
    bundle.load_project_config(&mut effective, &saved)?;
    assert_eq!(effective.string("machine_start_gcode"), Some("; installed profile"));
    assert!(!bundle.printers.current_is_dirty());

    saved.insert(
        "different_settings_to_system",
        Value::Strings(vec!["".into(), "".into(), "machine_start_gcode".into()]),
    );
    let mut effective = saved.clone();
    bundle.load_project_config(&mut effective, &saved)?;
    assert_eq!(effective.string("machine_start_gcode"), Some("; old profile default"));
    assert!(bundle.printers.current_is_dirty());
    Ok(())
}

#[test]
fn a_project_does_not_say_how_the_printer_is_reached() -> Result<()> {
    use orca_config::Value;
    let text = |s: &str| Value::String(s.into());
    let mut bundle = PresetBundle::default();
    let mut mine = DynamicConfig::full_print_config();
    mine.insert("printer_settings_id", text("Mine"));
    mine.insert("print_host", text("octopi.local"));
    mine.insert("printhost_apikey", text("secret"));
    bundle.load_config(&mine)?;

    let mut saved = mine.clone();
    saved.insert("print_host", text("elsewhere.invalid"));
    saved.insert("printhost_apikey", text(""));
    let mut effective = saved.clone();
    bundle.load_project_config(&mut effective, &saved)?;
    assert!(!effective.has("print_host"));
    let kept = |b: &PresetBundle| {
        let p = &b.printers.selected().unwrap().config;
        (p.string("print_host").map(str::to_owned), p.string("printhost_apikey").map(str::to_owned))
    };
    let own = (Some("octopi.local".to_owned()), Some("secret".to_owned()));
    assert_eq!(kept(&bundle), own);

    let mut config = DynamicConfig::default();
    config.insert("inherits", text("Mine"));
    config.insert("print_host", text("elsewhere.invalid"));
    let name = "Packed".to_owned();
    let item = EmbeddedPreset { name: name.clone(), kind: PresetKind::Machine, version: "2.5.5".into(), config };
    bundle.load_project_embedded_presets(&[item])?;
    bundle.printers.select(&name, true)?;
    assert_eq!(kept(&bundle), own);
    Ok(())
}
