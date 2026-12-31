//! Tab.cpp page, group and field order. ConfigManipulation.cpp dependencies.
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, Value};
use orca_presets::{Kind, PresetBundle};
use std::path::Path;

pub fn fields(kind: &str) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    include_str!("layout.tsv").lines().filter_map(move |line| {
        let mut f = line.split('\t');
        if f.next()? != kind {
            return None;
        }
        Some((f.next()?, f.next()?, f.next()?))
    })
}

pub struct Settings {
    pub variant: usize,
    pub mode: orca_config::defs::Mode,
    pub query: String,
    pub focus_search: bool,
    /// The setting to scroll to and mark, and when that began.
    pub show: Option<(&'static str, Option<f64>)>,
    pub profiles: crate::profiles::Profiles,
    pub bundle: Option<PresetBundle>,
    pub tab: &'static str,
    pub page: &'static str,
    /// The page of the process while the settings of the printer or a filament are open.
    pub process_page: &'static str,
    pub searching: bool,
    pub scope: crate::fields::Scope,
    pub draft: Option<(eframe::egui::Id, String)>,
    pub bed: Option<crate::bed_shape::Dialog>,
    pub nozzle_count: Option<crate::nozzle_cards::CountDialog>,
    pub ramming: Option<crate::ramming::Editor>,
    /// The colour picker of a filament setting.
    pub colour: Option<(crate::fields::Change, Box<crate::colour::Picker>)>,
    pub code: Option<(crate::fields::Change, crate::gcode_dialog::CodeEditor)>,
    pub plugin: Option<crate::plugin_fields::Open>,
    /// Former and new names of print modes since the program started.
    pub renamed_modes: Vec<[String; 2]>,
    pub question: Option<crate::modes_editor::Question>,
    pub string_hell: Option<u64>,
    /// The open list of compatible presets.
    pub choice: Option<crate::dependencies::Choice>,
    /// A list whose "All" was unticked while nothing is chosen yet.
    pub unlisted: Option<&'static str>,
    /// The lists whose "All" was unticked on this visit of the page, which locks their condition.
    pub locked: Vec<&'static str>,
    pub preset_load: Option<(crate::update::PresetLoad, crate::update::Prompt)>,
    pub pending: Option<(crate::fields::Change, crate::update::Prompt)>,
    /// A typed text with a question about it.
    pub typed: Option<crate::typed::Pending>,
    /// Messages about typed texts.
    pub errors: std::collections::VecDeque<crate::typed::Message>,
    pub wrapping_models: std::collections::BTreeSet<String>,
    /// `tool_head_display_names` of the models that have them: the left nozzle and the right one.
    pub tool_heads: std::collections::BTreeMap<String, [String; 2]>,
}
impl Settings {
    pub fn new(root: &Path) -> Self {
        let mut wrapping_models = std::collections::BTreeSet::new();
        let mut tool_heads = std::collections::BTreeMap::new();
        for entry in std::fs::read_dir(root.join("printers")).into_iter().flatten().flatten() {
            let Some(json) = std::fs::read(entry.path())
                .ok()
                .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            else {
                continue;
            };
            let base = &json["00.00.00.00"];
            let model = base["model_id"].as_str().unwrap_or_default().to_owned();
            // The left one is the deputy.
            let head = |id: &str| base["tool_head_display_names"][id]["nozzle"][0].as_str().map(str::to_owned);
            if let (Some(left), Some(right)) = (head("1"), head("0")) {
                tool_heads.insert(model.clone(), [left, right]);
            }
            if base["support_wrapping_detection"] == true {
                wrapping_models.insert(model);
            }
        }
        Self {
            variant: 0,
            // Profile-free editors expose the full tool set. Native startup applies Desktop::effective_mode.
            mode: orca_config::defs::Mode::Expert,
            query: String::new(),
            focus_search: false,
            show: None,
            profiles: Default::default(),
            bundle: None,
            tab: "Process",
            page: "Quality",
            process_page: "Quality",
            searching: false,
            draft: None,
            renamed_modes: vec![],
            question: None,
            scope: Default::default(),
            bed: None,
            nozzle_count: None,
            ramming: None,
            colour: None,
            code: None,
            plugin: None,
            string_hell: None,
            choice: None,
            unlisted: None,
            locked: Vec::new(),
            preset_load: None,
            pending: None,
            typed: None,
            errors: Default::default(),
            wrapping_models,
            tool_heads,
        }
    }
    pub fn load(&mut self, root: &Path, name: String) -> Result<(), String> {
        let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
        let b = PresetBundle::load_source_vendor(&root.join("profiles"), &name, true, &mut context)
            .map_err(|e| e.to_string())?;
        if b.printers.presets.is_empty() {
            return Err(format!("No printer profiles in {name}"));
        }
        self.bundle = Some(b);

        Ok(())
    }
}
impl Settings {
    /// Restore installed profiles from the resolved data directory.
    /// Never copy host credentials into the print configuration.
    pub fn restore(
        &mut self,
        data: &Path,
        app: &orca_presets::AppConfig,
        scene: &mut crate::scene::Scene,
    ) -> orca_presets::Result<()> {
        let folder = app.settings["app"]["preset_folder"].as_str().filter(|n| !n.is_empty()).unwrap_or("default");
        if Path::new(folder).file_name() != Some(folder.as_ref()) {
            return Err("Invalid preset folder".into());
        }
        let user = data.join("user").join(folder);
        let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
        let system = data.join("system");
        let mut b =
            if system.is_dir() { PresetBundle::load_system(&system, &mut context)? } else { PresetBundle::default() };
        let mut warnings = b.load_user_folder(&user, &mut context)?;
        // A file that cannot be written still gives a usable preset.
        if let Err(e) = b.save_completed() {
            warnings.push(e.to_string());
        }
        // The setup wizard replaces the installed profiles while a project is open.
        // Carry live project presets across before selecting them by name.
        if let Some(current) = &self.bundle {
            b.restore_project_presets(current)?;
        }
        b.normalize_compatible_presets();
        if app.settings["presets"]["machine"].as_str().is_some_and(|s| !s.is_empty()) {
            b.load_selections(app)?;
            b.limit_purge_mode();
            scene.config = b.full_config_secure()?;
            crate::nozzles::seed(&mut scene.config);
            if self.bundle.is_none() && scene.model.objects.is_empty() {
                scene.initialize_bed()?;
                for key in ["wipe_tower_x", "wipe_tower_y"] {
                    if let Some(position) = scene.config.get(key) {
                        b.project_config.insert(key, position.clone());
                    }
                }
            } else {
                scene.refresh_bed()?;
            }
        }
        self.bundle = Some(b);
        self.profiles.user = user;
        if !warnings.is_empty() {
            return Err(warnings.join("\n").into());
        }
        Ok(())
    }
    pub fn project(&mut self, root: &Path, scene: &mut crate::scene::Scene) -> orca_presets::Result<()> {
        let Some(project) = &scene.original else {
            if let Some(b) = self.bundle.as_mut() {
                b.reset_project_embedded_presets();
            }
            return Ok(());
        };
        let printer = scene.config.string("printer_settings_id").unwrap_or_default();
        if !printer.is_empty()
            && self.bundle.as_ref().is_none_or(|b| b.printers.find(printer).is_none())
            && let Some(vendor) = PresetBundle::find_vendor(&root.join("profiles"), Kind::Machine, printer)
        {
            self.load(root, vendor)?;
        }
        let b = self.bundle.get_or_insert_with(PresetBundle::default);
        b.reset_project_embedded_presets();
        b.load_project_embedded_presets(&project.presets)?;
        restore_project_colours(&mut scene.config);
        b.load_project_config(&mut scene.config, &project.config)?;
        if b.limit_purge_mode() {
            scene.config.set("prime_volume_mode", orca_config::Value::Enum(0))?;
        }
        scene.artwork = artwork(root, b, &scene.config);
        Ok(())
    }
}

/// Plater::sync_loaded_project_filament_config treats the saved slot colour as
/// authoritative. A default or stale multi-colour entry cannot replace it.
fn restore_project_colours(config: &mut DynamicConfig) {
    let Some(primary) = config.strings("filament_colour") else { return };
    let mut multi = config.strings("filament_multi_colour").unwrap_or_default().to_vec();
    multi.resize(primary.len(), String::new());
    for (multi, primary) in multi.iter_mut().zip(primary) {
        if multi.split_whitespace().next() != Some(primary.as_str()) {
            multi.clone_from(primary);
        }
    }
    config.insert("filament_multi_colour", Value::Strings(multi));
}

#[test]
fn project_colour_overrules_stale_multi_colour() {
    let mut config = DynamicConfig::default();
    config.insert("filament_colour", Value::Strings(vec!["#FF6600".into(), "#123456".into()]));
    config.insert("filament_multi_colour", Value::Strings(vec!["#26A69A".into(), "#123456 #000000".into()]));
    restore_project_colours(&mut config);
    assert_eq!(config.strings("filament_multi_colour").unwrap(), ["#FF6600", "#123456 #000000"]);
}

pub fn artwork(root: &Path, b: &PresetBundle, c: &DynamicConfig) -> Option<std::sync::Arc<crate::bed::Artwork>> {
    let id = c.string("printer_model")?;
    let (vendor, model) = b.vendors.iter().find_map(|(name, v)| Some((name, v.models.get(id)?)))?;
    // Another shape than that of the preset or its parents does not fit the model of the plate.
    let printers = b.collection(Kind::Machine);
    let area = c.points("printable_area");
    let mut preset = printers.selected().ok();
    let mut known = preset.is_none();
    while let Some(p) = preset.filter(|_| !known) {
        known = p.config.points("printable_area") == area;
        preset = p.config.string("inherits").and_then(|name| printers.find(name));
    }
    let custom = |key| c.string(key).unwrap_or_default();
    let mut art = crate::bed::Artwork::load(&root.join("profiles").join(vendor), model, known);
    if vendor == "BBL" {
        let kind = c.get("curr_bed_type").and_then(|v| crate::fields::text(v, 0)).unwrap_or_default();
        let extruders = c.floats("nozzle_diameter").map_or(1, <[f64]>::len);
        let points = area;
        let span = |axis: usize| {
            let values = points.iter().map(|p| p[axis] as f32);
            values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
        };
        art = art.with_type(&root.join("images"), model, extruders, &kind, [span(0), span(1)]);
    }
    Some(std::sync::Arc::new(art.with_custom(custom("bed_custom_model"), custom("bed_custom_texture"))))
}

#[cfg(test)]
mod tests {
    #[test]
    fn wall_and_shell_dependencies() {
        use orca_config::{DynamicConfig, Value};
        let enabled = |c: &DynamicConfig, k: &str| crate::rules::process(c, 0, true, false, false).enabled(k);
        let mut c = DynamicConfig::full_print_config();
        for layers in 0..=3 {
            c.insert("wall_loops", Value::Int(layers));
            c.insert("bottom_shell_layers", Value::Int(layers));
            c.insert("top_shell_layers", Value::Int(0));
            c.insert("spiral_mode", Value::Bool(true));
            assert_eq!(enabled(&c, "outer_wall_line_width"), layers > 0);
            assert_eq!(enabled(&c, "top_surface_density"), layers > 1);
            assert!(!enabled(&c, "top_shell_thickness"));
        }
    }
}

#[cfg(test)]
mod projects {
    use super::*;
    use orca_config::{DynamicConfig, Value};
    use orca_project::{EmbeddedPreset, PresetKind, Project};
    #[test]
    fn project_only_process_is_removed_on_new_project() -> orca_presets::Result<()> {
        let root = tempfile::tempdir()?;
        let mut settings = Settings::new(root.path());
        let mut b = PresetBundle::default();
        let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
        let parent = b.prints.parse_user(
            Kind::Process,
            br#"{"version":"2.5.5","name":"Base","print_settings_id":"Base","wall_loops":"6"}"#,
            &mut ctx,
        )?;
        let expected = parent.config.int("wall_loops");
        b.prints.presets.insert(parent.name.clone(), parent);
        settings.bundle = Some(b);
        let mut config = DynamicConfig::default();
        config.insert("inherits", Value::String("Base".into()));
        config.insert("print_settings_id", Value::String("Child".into()));
        let child = EmbeddedPreset { kind: PresetKind::Process, name: "Child".into(), version: "2.5.5".into(), config };
        let mut scene = crate::scene::Scene {
            original: Some(std::sync::Arc::new(Project { presets: vec![child], ..Default::default() })),
            ..Default::default()
        };
        settings.project(root.path(), &mut scene)?;
        assert_eq!(settings.bundle.as_ref().unwrap().prints.find("Child").unwrap().config.int("wall_loops"), expected);
        settings.project(root.path(), &mut crate::scene::Scene::default())?;
        assert!(settings.bundle.as_ref().unwrap().prints.find("Child").is_none());
        Ok(())
    }
}
