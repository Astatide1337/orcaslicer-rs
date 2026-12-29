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

pub fn enabled(c: &DynamicConfig, k: &str) -> bool {
    let n = |key| c.int(key).unwrap_or_default();
    let percent = |key| matches!(c.get(key).map(|v|&v.value),Some(Value::Percent(x)) if *x>0.);
    let spiral = c.bool("spiral_mode") == Some(true);
    let top = n("top_shell_layers") > 0 || (spiral && n("bottom_shell_layers") > 1);
    match k {
        "extra_perimeters_on_overhangs"
        | "ensure_vertical_shell_thickness"
        | "detect_thin_wall"
        | "detect_overhang_wall"
        | "seam_position"
        | "staggered_inner_seams"
        | "wall_sequence"
        | "outer_wall_line_width"
        | "inner_wall_speed"
        | "outer_wall_speed"
        | "small_perimeter_speed"
        | "small_perimeter_threshold"
        | "gap_infill_speed" => n("wall_loops") > 0,
        "infill_combination"
        | "sparse_infill_pattern"
        | "fill_multiline"
        | "infill_direction"
        | "infill_complete_top"
        | "minimum_sparse_infill_area"
        | "sparse_infill_filament_id"
        | "infill_shift_step"
        | "sparse_infill_rotate_template"
        | "symmetric_infill_y_axis" => percent("sparse_infill_density"),
        "top_surface_pattern" | "top_layer_direction" | "top_surface_speed" | "top_surface_line_width" => {
            top && percent("top_surface_density")
        }
        "top_surface_density" => top,
        "top_shell_thickness" => top && !spiral,
        "bottom_shell_thickness" | "bottom_surface_pattern" | "bottom_surface_density" | "bottom_layer_direction" => {
            n("bottom_shell_layers") > 0
        }
        "spiral_starting_flow_ratio" | "spiral_finishing_flow_ratio" => spiral,
        "spiral_mode_max_xy_smoothing" => spiral && c.bool("spiral_mode_smooth") == Some(true),
        _ => true,
    }
}

pub struct Settings {
    pub mode: orca_config::defs::Mode,
    pub query: String,
    pub focus_search: bool,
    pub vendor: String,
    pub vendors: Vec<String>,
    pub bundle: Option<PresetBundle>,
    pub tab: &'static str,
    pub page: &'static str,
    pub draft: Option<(&'static str, String)>,
}
impl Settings {
    pub fn new(root: &Path) -> Self {
        let mut vendors: Vec<_> = std::fs::read_dir(root.join("profiles"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| {
                let p = f.path();
                if !matches!(p.extension()?.to_str()?, "opc" | "json") {
                    return None;
                }
                Some(p.file_stem()?.to_str()?.to_owned())
            })
            .collect();
        vendors.sort();
        vendors.dedup();
        Self {
            mode: orca_config::defs::Mode::Expert,
            query: String::new(),
            focus_search: false,
            vendor: String::new(),
            vendors,
            bundle: None,
            tab: "Process",
            page: "Quality",
            draft: None,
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
        self.vendor = name;
        Ok(())
    }
}
pub fn select(b: &mut PresetBundle, kind: Kind, name: &str) -> orca_presets::Result<DynamicConfig> {
    if kind == Kind::Machine {
        b.select_printer(name)?;
    } else {
        b.collection_mut(kind).select(name, false)?;
        if kind == Kind::Filament {
            *b.filament_names.first_mut().ok_or("No active filament slot")? = name.into();
        }
    }
    b.full_config_secure()
}

impl Settings {
    /// Only an explicitly selected data directory supplies installed profiles.
    /// Never copy host credentials into the print configuration.
    pub fn restore(&mut self, data: &Path, scene: &mut crate::scene::Scene) -> orca_presets::Result<()> {
        let app = orca_presets::AppConfig::load(&data.join("OrcaSlicer.conf"))?;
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
        warnings.extend(b.physical_printers.load(&data.join("physical_printer"), &mut context)?);
        b.normalize_compatible_presets();
        if app.settings["presets"]["machine"].as_str().is_some_and(|s| !s.is_empty()) {
            b.load_selections(&app)?;
            scene.config = b.full_config_secure()?;
            scene.refresh_bed()?;
        }
        self.bundle = Some(b);
        self.vendor = "Installed".into();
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
        b.load_config(&scene.config)?;
        scene.artwork = artwork(root, b, &scene.config);
        Ok(())
    }
}

pub fn artwork(root: &Path, b: &PresetBundle, c: &DynamicConfig) -> Option<std::sync::Arc<crate::bed::Artwork>> {
    let id = c.string("printer_model")?;
    let (vendor, model) = b.vendors.iter().find_map(|(name, v)| Some((name, v.models.get(id)?)))?;
    Some(std::sync::Arc::new(crate::bed::Artwork::load(&root.join("profiles").join(vendor), model)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wall_and_shell_dependencies() {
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
