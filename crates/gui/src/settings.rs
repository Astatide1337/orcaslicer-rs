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
        Self { vendor: String::new(), vendors, bundle: None, tab: "Process", page: "Quality", draft: None }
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
            b.filament_names[0] = name.into();
        }
    }
    b.full_config_secure()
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
