//! ConfigManipulation::update_print_fff_config. Work on a candidate config:
//! answering a question must not expose a half-updated project to the slicer.
use crate::rules::number;
use orca_config::{DynamicConfig, FloatOrPercent, Value, enums::*};
use orca_presets::Kind;
/// A text whose `%d`, `%s` and `%1%` take these values in turn.
pub type Part = (&'static str, Vec<String>);
#[derive(Debug)]
pub struct Prompt {
    pub text: &'static str,
    pub note: &'static str,
    pub choice: &'static str,
    pub limit: Option<f64>,
    /// The message in place of `text` when it holds values.
    pub parts: Vec<Part>,
}
#[derive(Default)]
pub struct Answers {
    pub history: Vec<bool>,
    cursor: usize,
}
impl Answers {
    #[cfg(test)]
    pub fn replay(history: Vec<bool>) -> Self {
        Self { history, cursor: 0 }
    }
    pub fn rewind(&mut self) {
        self.cursor = 0;
    }
    pub fn ask(&mut self, text: &'static str, note: &'static str, choice: &'static str) -> Result<bool, Prompt> {
        let index = self.cursor;
        self.cursor += 1;
        self.history.get(index).copied().ok_or(Prompt { text, note, choice, limit: None, parts: vec![] })
    }
    pub fn tell(&mut self, parts: Vec<Part>) -> Result<(), Prompt> {
        self.warn("").map_err(|p| Prompt { parts, ..p })
    }
    pub fn warn(&mut self, text: &'static str) -> Result<(), Prompt> {
        self.ask(text, "", "").map(|_| ())
    }
}
pub fn put(c: &mut DynamicConfig, k: &str, v: Value) {
    if let Some(o) = c.get_mut(k) {
        o.value = v;
    }
}
pub fn firmware(c: &mut DynamicConfig, i: usize, a: &mut Answers) -> Result<(), Prompt> {
    if c.bool("use_firmware_retraction") == Some(true)
        && number(c, "wipe", i) != 0.
        && number(c, "retract_before_wipe", i) < 100.
    {
        if a.ask(WIPE_QUESTION, "", "Firmware Retraction")? {
            if let Some(Value::Bools(v)) = c.get_mut("wipe").map(|x| &mut x.value) {
                v.fill(0);
            }
            if let Some(Value::Percents(v)) = c.get_mut("retract_before_wipe").map(|x| &mut x.value) {
                v.fill(100.);
            }
        } else {
            put(c, "use_firmware_retraction", Value::Bool(false));
        }
    }
    Ok(())
}

pub fn filament(c: &mut DynamicConfig, index: usize, a: &mut Answers) -> Result<(), Prompt> {
    for (key, min, reset, text) in [
        ("filament_max_volumetric_speed", 0.5, 0.5, "Too small max volumetric speed.\nValue was reset to 0.5"),
        ("filament_ironing_spacing", 0.05, 0.1, "Ironing spacing too small\nIt has been reset to 0.1"),
    ] {
        if let Some(Value::Floats(values)) = c.get_mut(key).map(|option| &mut option.value)
            && let Some(value) = values.get_mut(index)
            && *value < min
        {
            a.warn(text)?;
            *value = reset;
        }
    }
    Ok(())
}

pub struct Context<'a> {
    pub global: bool,
    pub bambu: bool,
    pub previous: &'a DynamicConfig,
    pub filaments: usize,
    pub variable: bool,
    pub wrapping: bool,
    pub simple: bool,
    /// The types of the filaments that the models use.
    pub types: Vec<String>,
}
const HEIGHT_LIMITS: &str = "Layer height is outside the limits set in Printer Settings -> Extruder -> Layer height limits, this may cause printing quality issues.";
const ADJUST_HEIGHT: &str = "Adjust it to the limit (%g mm) automatically?";
const HEIGHT_TOO_SMALL: &str = "Layer height is too small. It will be set to the minimum (%g mm).";

pub fn layer_height_limit(config: &DynamicConfig, a: &mut Answers) -> Result<Option<f64>, Prompt> {
    let floor = config.floats("min_layer_height").unwrap_or_default().iter().copied().reduce(f64::min).unwrap_or(0.);
    let ceiling = config.floats("max_layer_height").unwrap_or_default().iter().copied().reduce(f64::max).unwrap_or(0.);
    let height = config.float("layer_height").unwrap_or_default();
    let warn = |p: Prompt, limit| Prompt { limit: Some(limit), ..p };
    if floor > 1e-6 && height < 1e-6 {
        a.warn(HEIGHT_TOO_SMALL).map_err(|p| warn(p, floor))?;
        return Ok(Some(floor));
    }
    let limit = if ceiling > 1e-6 && height > ceiling + 1e-6 {
        ceiling
    } else if floor > 1e-6 && height < floor - 1e-6 {
        floor
    } else {
        return Ok(None);
    };
    let adjust = a.ask(HEIGHT_LIMITS, ADJUST_HEIGHT, "Adjust").map_err(|p| warn(p, limit))?;
    Ok(adjust.then_some(limit))
}

pub fn process(c: &mut DynamicConfig, ctx: &Context<'_>, a: &mut Answers) -> Result<(), Prompt> {
    if c.bool("belt_printer") == Some(true) && (number(c, "raft_layers", 0) > 0. || number(c, "draft_shield", 0) != 0.)
    {
        a.warn("Raft and draft shield are not available on belt printers.\nThey have been disabled.")?;
        put(c, "raft_layers", Value::Int(0));
        put(c, "draft_shield", Value::Enum(DraftShield::Disabled as i32));
    }
    let height = number(c, "layer_height", 0);
    for (k, min, reset, text) in [
        ("layer_height", 1e-4, 0.2, "Layer height too small\nIt has been reset to 0.2"),
        ("ironing_spacing", 0.05, 0.1, "Ironing spacing too small\nIt has been reset to 0.1"),
        ("support_ironing_spacing", 0.05, 0.1, "Ironing spacing too small\nIt has been reset to 0.1"),
        (
            "initial_layer_print_height",
            1e-4,
            0.2,
            "Zero initial layer height is invalid.\n\nThe first layer height will be reset to 0.2.",
        ),
    ] {
        if number(c, k, 0) < min {
            a.warn(text)?;
            put(c, k, Value::Float(reset));
        }
    }
    for k in ["xy_hole_compensation", "xy_contour_compensation"] {
        if number(c, k, 0).abs() > 2. {
            a.warn(SIZE_WARNING)?;
            put(c, k, Value::Float(0.));
        }
    }
    if number(c, "elefant_foot_compensation", 0) > 1. {
        a.warn(FOOT_WARNING)?;
        put(c, "elefant_foot_compensation", Value::Float(0.));
    }
    if !ctx.wrapping {
        put(c, "enable_wrapping_detection", Value::Bool(false));
    }
    let spiral = [
        ("wall_loops", Value::Int(1)),
        ("top_shell_layers", Value::Int(0)),
        ("sparse_infill_density", Value::Percent(0.)),
        ("enable_support", Value::Bool(false)),
        ("enforce_support_layers", Value::Int(0)),
        ("detect_thin_wall", Value::Bool(false)),
        ("overhang_reverse", Value::Bool(false)),
        ("timelapse_type", Value::Enum(TimelapseType::Traditional as i32)),
        ("enable_wrapping_detection", Value::Bool(false)),
    ];
    if c.bool("spiral_mode") == Some(true)
        && spiral.iter().any(|(k, v)| c.get(k).is_some_and(|o| !o.equals(&v.clone().into()).unwrap_or(false)))
    {
        let yes = a.ask(
            SPIRAL_WARNING,
            if c.enumeration("printer_structure") == Some(PrinterStructure::I3) {
                " But machines with I3 structure will not generate timelapse videos."
            } else {
                ""
            },
            if ctx.global { SPIRAL_QUESTION } else { "" },
        )?;
        if yes || !ctx.global {
            for (k, v) in spiral {
                put(c, k, v);
            }
        } else {
            put(c, "spiral_mode", Value::Bool(false));
        }
    }
    if c.bool("alternate_extra_wall") == Some(true)
        && c.enumeration("ensure_vertical_shell_thickness") == Some(EnsureVerticalShellThickness::All)
    {
        let yes = a.ask(
            "Alternate extra wall doesn't work well when ensure vertical shell thickness is set to All.",
            "",
            if ctx.global { ALTERNATE_QUESTION } else { "" },
        )?;
        if yes || !ctx.global {
            put(c, "ensure_vertical_shell_thickness", Value::Enum(EnsureVerticalShellThickness::Moderate as i32));
        } else {
            put(c, "alternate_extra_wall", Value::Bool(false));
        }
    }
    if ctx.bambu
        && c.bool("enable_prime_tower") == Some(true)
        && c.enumeration("wipe_tower_wall_type") == Some(WipeTowerWallType::Cone)
    {
        put(c, "wipe_tower_wall_type", Value::Enum(WipeTowerWallType::Rectangle as i32));
    }
    if c.bool("enable_support") == Some(true) {
        if ctx.global && ctx.previous.bool("enable_support") != Some(true) {
            put(c, "detect_overhang_wall", Value::Bool(true));
        }
        let tree = matches!(c.enumeration("support_type"), Some(SupportType::TreeAuto | SupportType::Tree));
        use SupportMaterialStyle::*;
        if let Some(style) = c.enumeration("support_style")
            && style != Default
            && tree == matches!(style, Grid | Snug)
        {
            put(c, "support_style", Value::Enum(Default as i32));
        }
    }
    for key in [
        "support_filament",
        "support_interface_filament",
        "wipe_tower_filament",
        "outer_wall_filament_id",
        "inner_wall_filament_id",
        "sparse_infill_filament_id",
        "internal_solid_filament_id",
        "top_surface_filament_id",
        "bottom_surface_filament_id",
    ] {
        let Some(id) = c.int(key).filter(|v| *v > 0) else { continue };
        let mixed = matches!(c.get("filament_is_mixed").map(|o|&o.value),Some(Value::Bools(v)) if v.get(id as usize-1)==Some(&1));
        if id as usize > ctx.filaments {
            put(c, key, Value::Int(ctx.previous.int(key).unwrap_or_default()));
        } else if mixed && !key.ends_with("_id") {
            put(c, key, Value::Int(0));
        }
    }
    if ctx.variable
        && c.bool("enable_mixed_color_sublayer") == Some(true)
        && ctx.previous.bool("enable_mixed_color_sublayer") != Some(true)
    {
        a.warn(
            "Using variable layer height together with mixed color sublayer may result in poor color mixing quality.",
        )?;
    }
    if c.enumeration("seam_slope_type") != Some(SeamScarfType::None)
        && c.abs_value("seam_slope_start_height").is_ok_and(|h| h >= height)
    {
        a.warn("seam_slope_start_height needs to be smaller than layer_height.\nReset to 0.")?;
        put(c, "seam_slope_start_height", Value::FloatOrPercent(FloatOrPercent::new(0., false)));
    }
    let skin = number(c, "skin_infill_depth", 0) as f32;
    if number(c, "infill_lock_depth", 0) > skin as f64 {
        a.warn("Lock depth should be smaller than skin depth.\nReset to 50% of skin depth.")?;
        put(c, "infill_lock_depth", Value::Float((skin / 2.) as f64));
    }
    if c.enumeration("fuzzy_skin_mode") != Some(FuzzySkinMode::Displacement)
        && c.enumeration("wall_generator") != Some(PerimeterGeneratorType::Arachne)
    {
        if a.ask(
            "Both [Extrusion] and [Combined] modes of Fuzzy Skin require the Arachne Wall Generator to be enabled.",
            "",
            FUZZY_QUESTION,
        )? {
            put(c, "wall_generator", Value::Enum(PerimeterGeneratorType::Arachne as i32));
        } else {
            put(c, "fuzzy_skin_mode", Value::Enum(FuzzySkinMode::Displacement as i32));
        }
    }
    Ok(())
}

/// Tab::load_current_preset calls each tab's update before reloading its fields.
pub struct CorrectedPresets {
    pub config: DynamicConfig,
    pub changes: Vec<(Kind, DynamicConfig)>,
}

pub struct PresetLoad {
    pub before: DynamicConfig,
    pub kinds: Vec<Kind>,
    pub history: Vec<bool>,
}
impl PresetLoad {
    pub fn correct(&self, context: &Context<'_>, slot: usize) -> Result<CorrectedPresets, Prompt> {
        let mut answers = Answers { history: self.history.clone(), cursor: 0 };
        let mut config = self.before.clone();
        let mut changes = Vec::new();
        for &kind in &self.kinds {
            let old = config.clone();
            match kind {
                Kind::Process => process(&mut config, context, &mut answers)?,
                Kind::Machine => {
                    for index in 0..config.floats("nozzle_diameter").map_or(1, <[f64]>::len) {
                        firmware(&mut config, index, &mut answers)?;
                    }
                }
                Kind::Filament => filament(&mut config, slot, &mut answers)?,
            }
            let rules = match kind {
                Kind::Process => crate::rules::process(&config, 0, true, context.bambu, context.wrapping),
                Kind::Machine => crate::rules::printer(&config, 0, context.bambu, true, context.wrapping),
                Kind::Filament => crate::rules::filament(&config, slot, context.bambu),
            };
            for (key, value) in rules.corrections {
                put(&mut config, key, value);
            }
            if !old.diff(&config).is_empty() {
                changes.push((kind, old));
            }
        }
        Ok(CorrectedPresets { config, changes })
    }
}

const WIPE_QUESTION: &str = "The Retract before wipe option could be only 100% when using the Firmware Retraction mode.\n\nShall I set it to 100% in order to enable Firmware Retraction?";
const SIZE_WARNING: &str = "This setting is only used for tuning model size by small amounts.\nFor example, when the model size has small errors or when tolerances are incorrect. For large adjustments, please use the model scale function.\n\nThe value will be reset to 0.";
const FOOT_WARNING: &str = "The elephant foot compensation value is too large.\nIf there are significant elephant foot issues, please check other settings.\nThe bed temperature may be too high, for example.\n\nThe value will be reset to 0.";
const SPIRAL_WARNING: &str = "Spiral mode only works when wall loops is 1, support is disabled, clumping detection by probing is disabled, top shell layers is 0, sparse infill density is 0 and timelapse type is traditional.";
const SPIRAL_QUESTION: &str = "Change these settings automatically?\nYes - Change these settings and enable spiral/vase mode automatically\nNo  - Cancel enabling spiral mode";
const ALTERNATE_QUESTION: &str = "Change these settings automatically?\nYes - Change ensure vertical shell thickness to Moderate and enable alternate extra wall\nNo  - Don't use alternate extra wall";
const FUZZY_QUESTION: &str = "Change these settings automatically?\nYes - Enable Arachne Wall Generator\nNo  - Disable Arachne Wall Generator and set [Displacement] mode of the Fuzzy Skin";

#[test]
fn layer_height_limit_can_be_adjusted_or_ignored() {
    let mut config = DynamicConfig::default();
    config.insert("min_layer_height", Value::Floats(vec![0.1, 0.12]));
    config.insert("max_layer_height", Value::Floats(vec![0.25, 0.28]));
    config.insert("layer_height", Value::Float(0.3));
    let prompt = layer_height_limit(&config, &mut Answers::default()).unwrap_err();
    assert_eq!(prompt.limit, Some(0.28));
    assert_eq!(prompt.choice, "Adjust");
    for (answer, result) in [(true, Some(0.28)), (false, None)] {
        let mut answers = Answers { history: vec![answer], cursor: 0 };
        assert_eq!(layer_height_limit(&config, &mut answers).unwrap(), result);
    }
}

#[test]
fn preset_load_replays_questions_and_normalizes_support_style() {
    let mut before = DynamicConfig::full_print_config();
    before.insert("layer_height", Value::Float(0.));
    before.insert("enable_support", Value::Bool(true));
    before.insert("support_type", Value::Enum(SupportType::NormalAuto as i32));
    before.insert("support_style", Value::Enum(SupportMaterialStyle::TreeHybrid as i32));
    let ctx = Context {
        global: true,
        bambu: true,
        previous: &before,
        filaments: 1,
        variable: false,
        wrapping: true,
        simple: false,
        types: vec![],
    };
    let mut load = PresetLoad { before: before.clone(), kinds: vec![Kind::Process], history: vec![] };
    assert_eq!(load.correct(&ctx, 0).err().unwrap().text, "Layer height too small\nIt has been reset to 0.2");
    assert_eq!(before.float("layer_height"), Some(0.));
    load.history.push(true);
    let result = load.correct(&ctx, 0).ok().unwrap();
    assert_eq!(result.config.float("layer_height"), Some(0.2));
    assert_eq!(result.config.enumeration("support_style"), Some(SupportMaterialStyle::Default));
    assert_eq!(result.changes.len(), 1);
}
