//! `Tab::on_value_change`: what follows from the change of one setting before the checks of the whole tab.
use crate::{
    rules::number,
    update::{Answers, Context, Prompt, layer_height_limit, put},
};
use orca_config::{DynamicConfig, Value, cxx::stream_f64, enums::*};
use orca_export::material;

const NOZZLE_CHANGE: &str = "Prime tower is required for nozzle changing. There may be flaws on the model without prime tower. Are you sure you want to disable prime tower?";
const SMOOTH_NEEDS_TOWER: &str = "A prime tower is required for smooth timelapse mode. There may be flaws on the model without a prime tower. Are you sure you want to disable the prime tower?";
const CLUMPING_NEEDS_TOWER: &str = "A prime tower is required for clumping detection. There may be flaws on the model without prime tower. Are you sure you want to disable prime tower?";
const PRECISE_AND_TOWER: &str =
    "Enabling both precise Z height and the prime tower may cause slicing errors. Do you still want to enable?";
const CLUMPING_WITHOUT_TOWER: &str = "A prime tower is required for clumping detection. There may be flaws on the model without prime tower. Do you still want to enable clumping detection?";
const TOWER_AND_PRECISE: &str = "Enabling both precise Z height and the prime tower may cause slicing errors. Do you still want to enable precise Z height?";
const SMOOTH_AND_SPARSE: &str = "Smooth timelapse needs a prime tower on every layer, which is not compatible with \"No sparse layers\". \"No sparse layers\" has been turned off.";
const SMOOTH_WITHOUT_TOWER: &str = "A prime tower is required for smooth timelapse mode. There may be flaws on the model without prime tower. Do you want to enable the prime tower?";
const SPARSE_AND_SMOOTH: &str = "\"No sparse layers\" is not compatible with smooth timelapse, which needs a prime tower on every layer. Timelapse has been switched to traditional mode.";
const BY_OBJECT: &str = "The current printer does not support timelapse in Traditional Mode when printing By-Object.";
const SUPPORT_BASE: &str =
    "Non-soluble support materials are not recommended for support base.\nAre you sure to use them for support base?\n";
const SUPPORT_INTERFACE: &str = "When using support material for the support interface, we recommend the following settings:\n0 top Z distance, 0 interface spacing, interlaced rectilinear pattern and disable independent support layer height.";
const SOLUBLE_INTERFACE: &str = "When using soluble material for the support interface, we recommend the following settings:\n0 top Z distance, 0 interface spacing, interlaced rectilinear pattern, disable independent support layer height and use soluble materials for both support interface and support base.";
const CHANGE_THESE: &str = "Change these settings automatically?\nYes - Change these settings automatically.\nNo  - Do not change these settings for me.";
const OVERHANGS: &str = "Enabling this option will modify the model's shape. If your print requires precise dimensions or is part of an assembly, it's important to double-check whether this change in geometry impacts the functionality of your print.";
const ROTATION: &str = "Infill patterns are typically designed to handle rotation automatically to ensure proper printing and achieve their intended effects (e.g., Gyroid, Cubic). Rotating the current sparse infill pattern may lead to insufficient support. Please proceed with caution and thoroughly check for any potential printing issues. Are you sure you want to enable this option?";
const SURE: &str = "Are you sure you want to enable this option?";
const CUT: &str = "Experimental feature: Retracting and cutting off the filament at a greater distance during filament changes to minimize flush. Although it can notably reduce flush, it may also elevate the risk of nozzle clogs or other printing complications.";
const CUT_FILAMENT: &str = "Experimental feature: Retracting and cutting off the filament at a greater distance during filament changes to minimize flush. Although it can notably reduce flush, it may also elevate the risk of nozzle clogs or other printing complications. Please use with the latest printer firmware.";

const NOZZLES: &str = "This is a single extruder multi-material printer, diameters of all extruders will be set to the new value. Do you want to proceed?";

/// The title of the dialog with this text, if it has one of its own.
pub fn title(text: &str) -> &'static str {
    match text {
        NOZZLE_CHANGE
        | SMOOTH_NEEDS_TOWER
        | CLUMPING_NEEDS_TOWER
        | PRECISE_AND_TOWER
        | CLUMPING_WITHOUT_TOWER
        | TOWER_AND_PRECISE
        | SMOOTH_AND_SPARSE
        | SMOOTH_WITHOUT_TOWER
        | SPARSE_AND_SMOOTH => "Warning",
        SUPPORT_INTERFACE | SOLUBLE_INTERFACE => "Suggestion",
        NOZZLES => "Nozzle diameter",
        _ => "",
    }
}

pub fn process(c: &mut DynamicConfig, key: &str, ctx: &Context<'_>, a: &mut Answers) -> Result<(), Prompt> {
    let on = c.bool(key) == Some(true);
    let tower = c.bool("enable_prime_tower") == Some(true);
    let smooth = c.enumeration("timelapse_type") == Some(TimelapseType::Smooth);
    let flag = |c: &mut DynamicConfig, key, value| put(c, key, Value::Bool(value));
    match key {
        "enable_prime_tower" if on => {
            if c.bool("precise_z_height") == Some(true) && !a.ask(PRECISE_AND_TOWER, "", "Yes")? {
                flag(c, key, false);
            }
        }
        "enable_prime_tower" => {
            let several =
                c.ints("extruder_max_nozzle_count").is_some_and(|v| v.iter().any(|&n| n > 1 && n != i32::MAX));
            if several && !a.ask(NOZZLE_CHANGE, "", "Yes")? {
                flag(c, key, true);
            }
            let kept = smooth && !a.ask(SMOOTH_NEEDS_TOWER, "", "Yes")?;
            let clumping = c.bool("enable_wrapping_detection") == Some(true);
            if kept || clumping && !a.ask(CLUMPING_NEEDS_TOWER, "", "Yes")? {
                flag(c, key, true);
            }
        }
        "enable_wrapping_detection" if on && !tower && !a.ask(CLUMPING_WITHOUT_TOWER, "", "Yes")? => {
            flag(c, key, false);
        }
        "precise_z_height" if on && tower && !a.ask(TOWER_AND_PRECISE, "", "Yes")? => flag(c, key, false),
        "timelapse_type" if smooth => {
            if c.bool("wipe_tower_no_sparse_layers") == Some(true) {
                a.warn(SMOOTH_AND_SPARSE)?;
                flag(c, "wipe_tower_no_sparse_layers", false);
            }
            if !tower && a.ask(SMOOTH_WITHOUT_TOWER, "", "Yes")? {
                flag(c, "enable_prime_tower", true);
            }
        }
        "wipe_tower_no_sparse_layers" if on && smooth => {
            a.warn(SPARSE_AND_SMOOTH)?;
            put(c, "timelapse_type", Value::Enum(TimelapseType::Traditional as i32));
        }
        "print_sequence"
            if c.enumeration(key) == Some(PrintSequence::ByObject)
                && c.enumeration("printer_structure") == Some(PrinterStructure::I3)
                && !a.ask(BY_OBJECT, "Still print by object?", "Yes")? =>
        {
            put(c, key, Value::Enum(PrintSequence::ByLayer as i32));
        }
        "support_type" if ctx.simple => {
            put(c, "support_style", Value::Enum(SupportMaterialStyle::Default as i32));
        }
        "support_filament" => {
            let slot = c.int(key).unwrap_or_default() - 1;
            let tpu = has(ctx, &["TPU", "TPU-AMS"]);
            if is_support(c, slot, ctx) && !is_soluble(c, slot) && !tpu && !a.ask(SUPPORT_BASE, "", "Yes")? {
                put(c, key, Value::Int(0));
            }
        }
        "support_interface_filament" => support_interface(c, ctx, a)?,
        "make_overhang_printable" if on && !a.ask(OVERHANGS, SURE, "Enable")? => flag(c, key, false),
        "sparse_infill_rotate_template" => {
            use InfillPattern::*;
            let safe = matches!(
                c.enumeration("sparse_infill_pattern"),
                Some(Rectilinear | Line | ZigZag | CrossZag | LockedZag)
            );
            let empty = |c: &DynamicConfig| c.string(key).unwrap_or_default().is_empty();
            if !safe && !empty(c) && empty(ctx.previous) && !a.ask(ROTATION, SURE, "Enable")? {
                put(c, key, Value::String(String::new()));
            }
        }
        "layer_height" => {
            if let Some(limit) = layer_height_limit(c, a)? {
                put(c, key, Value::Float(limit));
            }
        }
        _ => {}
    }
    Ok(())
}
fn has(ctx: &Context<'_>, types: &[&str]) -> bool {
    ctx.types.iter().any(|t| types.contains(&t.as_str()))
}
fn is_soluble(c: &DynamicConfig, slot: i32) -> bool {
    usize::try_from(slot).is_ok_and(|slot| c.bools("filament_soluble").is_some_and(|v| v.get(slot) == Some(&1)))
}
/// `is_support_filament` without the strict check: PLA and PETG support each other.
fn is_support(c: &DynamicConfig, slot: i32, ctx: &Context<'_>) -> bool {
    let Ok(slot) = usize::try_from(slot) else { return false };
    let other: &[&str] = match c.strings("filament_type").and_then(|v| v.get(slot)).map(String::as_str) {
        Some("PETG") => &["PLA"],
        Some("PLA") => &["PETG", "TPU", "TPU-AMS"],
        _ => &[],
    };
    has(ctx, other) || c.bools("filament_is_support").is_some_and(|v| v.get(slot) == Some(&1))
}
fn support_interface(c: &mut DynamicConfig, ctx: &Context<'_>, a: &mut Answers) -> Result<(), Prompt> {
    let base = c.int("support_filament").unwrap_or_default() - 1;
    let slot = c.int("support_interface_filament").unwrap_or_default() - 1;
    let pattern = SupportMaterialInterfacePattern::RectilinearInterlaced;
    let fits = number(c, "support_top_z_distance", 0) == 0.
        && number(c, "support_interface_spacing", 0) == 0.
        && c.enumeration("support_interface_pattern") == Some(pattern);
    let soluble = is_soluble(c, slot);
    let mixed = soluble && !is_soluble(c, base);
    if !(is_support(c, slot, ctx) && !fits || mixed) {
        return Ok(());
    }
    if a.ask(if soluble { SOLUBLE_INTERFACE } else { SUPPORT_INTERFACE }, "", CHANGE_THESE)? {
        put(c, "support_top_z_distance", Value::Float(0.));
        put(c, "support_interface_spacing", Value::Float(0.));
        put(c, "support_interface_pattern", Value::Enum(pattern as i32));
        put(c, "independent_support_layer_height", Value::Bool(false));
        let pla = c.strings("filament_type").and_then(|v| v.get(slot as usize)).is_some_and(|t| t == "PLA");
        if pla && has(ctx, &["TPU", "TPU-AMS"]) || mixed {
            put(c, "support_filament", Value::Int(slot + 1));
        }
    }
    Ok(())
}

/// `ConfigManipulation::check_nozzle_recommended_temperature_range` and the other checks of temperatures.
fn temperatures(c: &mut DynamicConfig, key: &str, index: usize, a: &mut Answers) -> Result<(), Prompt> {
    let whole = |c: &DynamicConfig, key, i| number(c, key, i) as i32;
    let text = |v: i32| v.to_string();
    let columns = c.ints("filament_self_index").filter(|v| c.get(key).is_some_and(|o| o.len() == Some(v.len())));
    let slot = columns.and_then(|v| v.get(index)).map_or(index, |&f| (f - 1).max(0) as usize);
    let types = c.strings("filament_type").unwrap_or_default();
    let kind = types.get(slot).or(types.first()).cloned().unwrap_or_default();
    let material = material::ALL.iter().find(|m| m.name == kind);
    let low = whole(c, "nozzle_temperature_range_low", index);
    let high = whole(c, "nozzle_temperature_range_high", index);
    match key {
        "nozzle_temperature_range_low" | "nozzle_temperature_range_high" => {
            let (least, most) = material.map_or((190, 300), |m| m.temperature);
            let name = if material.is_some() { kind } else { "Unknown".into() };
            let mut parts = vec![];
            if low < least {
                let text = "A minimum temperature above %d℃ is recommended for %s.\n";
                parts.push((text, vec![least.to_string(), name.clone()]));
            }
            if high > most {
                parts.push(("A maximum temperature below %d℃ is recommended for %s.\n", vec![most.to_string(), name]));
            }
            if low > high {
                let text =
                    "The recommended minimum temperature cannot be higher than the recommended maximum temperature.\n";
                parts.push((text, vec![]));
            }
            if !parts.is_empty() {
                parts.push(("Please check.\n", vec![]));
                a.tell(parts)?;
            }
        }
        "nozzle_temperature" | "nozzle_temperature_initial_layer"
            if !(low..=high.max(low)).contains(&whole(c, key, index)) || low > high =>
        {
            let range = "The recommended nozzle temperature for this filament type is [%d, %d] degrees Celsius.";
            a.tell(vec![(CLOG, vec![]), (range, vec![text(low), text(high)])])?;
        }
        "chamber_temperature" | "chamber_minimal_temperature" => {
            let target = whole(c, "chamber_temperature", index);
            if key == "chamber_temperature"
                && c.bool("support_chamber_temp_control") == Some(true)
                && let Some(most) = material.map(|m| m.chamber.1).filter(|&most| most < target)
            {
                a.tell(vec![(CHAMBER, vec![text(most)])])?;
            }
            let least = whole(c, "chamber_minimal_temperature", index);
            if least > target {
                a.tell(vec![(CHAMBER_START, vec![text(least), text(target)])])?;
                if let Some(Value::Ints(v)) = c.get_mut("chamber_minimal_temperature").map(|o| &mut o.value)
                    && let Some(v) = v.get_mut(index)
                {
                    *v = target;
                }
            }
        }
        "adaptive_pressure_advance_model" => {
            let models = c.strings(key).unwrap_or_default();
            if let Some((text, line)) = models.get(index).or(models.first()).and_then(|model| invalid_model(model)) {
                let title = "Adaptive Pressure Advance model validation failed:\n";
                a.tell(vec![(title, vec![]), (text, vec![line.to_string()])])?;
            }
        }
        _ => {}
    }
    Ok(())
}
/// `AdaptivePAProcessor::validate_adaptive_pa_model`: what is wrong with a model, and the number of the line.
fn invalid_model(model: &str) -> Option<(&'static str, usize)> {
    let lines = model.split('\n').enumerate();
    let mut checked = lines.filter_map(|(i, line)| {
        let fields: Vec<_> = line.split(',').map(|f| f.trim_matches([' ', '\t', '\r'])).collect();
        if fields == [""] {
            return None;
        }
        // A comma at the end counts only before another field.
        let commas = if line.ends_with(',') { fields.len() - 2 } else { fields.len() - 1 };
        let numbers: Vec<_> = fields.iter().map(|f| stream_f64(f)).collect();
        let text = if fields.iter().any(|f| f.bytes().any(|c| !c.is_ascii_digit() && c != b'.')) {
            "Line %1%: only numbers, commas and dots are allowed"
        } else if commas != 2 {
            "Line %1%: must contain exactly 3 comma-separated values (PA, flow, acceleration)"
        } else if numbers.iter().any(|n| !n.ok) {
            "Line %1%: invalid numeric value"
        } else if numbers[0].value >= 2. {
            "Line %1%: PA value must be less than 2"
        } else if numbers[1].value <= numbers[0].value {
            "Line %1%: flow value must be greater than PA value"
        } else if numbers[2].value <= numbers[1].value {
            "Line %1%: acceleration value must be greater than flow value"
        } else {
            return None;
        };
        Some((text, i + 1))
    });
    checked.next()
}
const CLOG: &str = "The nozzle may become clogged when the temperature is out of the recommended range.\nPlease make sure whether to use this temperature to print.\n\n";
const CHAMBER: &str = "Current chamber temperature is higher than the material's safe temperature; this may result in material softening and nozzle clogs. The maximum safe temperature for the material is %d";
const CHAMBER_START: &str = "The minimal chamber temperature (%d℃) is higher than the target chamber temperature (%d℃). The minimal value is the threshold at which printing starts while the chamber keeps heating toward the target, so it should not exceed it. It will be clamped to the target.";

pub fn filament(c: &mut DynamicConfig, key: &str, index: usize, a: &mut Answers) -> Result<(), Prompt> {
    temperatures(c, key, index, a)?;
    let value = number(c, key, index);
    let mut put = |key, value| {
        if let Some(Value::Floats(v)) = c.get_mut(key).map(|o| &mut o.value)
            && let Some(v) = v.get_mut(index)
        {
            *v = value;
        }
    };
    use std::f64::consts::PI;
    match key {
        "pellet_flow_coefficient" => put("filament_diameter", (4. / (PI * value)).sqrt()),
        "filament_diameter" => put("pellet_flow_coefficient", 4. / (value.powi(2) * PI)),
        "filament_long_retractions_when_cut" if value == 1. => a.warn(CUT_FILAMENT)?,
        _ => {}
    }
    Ok(())
}

pub fn printer(c: &mut DynamicConfig, key: &str, i: usize, bambu: bool, a: &mut Answers) -> Result<(), Prompt> {
    let count = c.floats("nozzle_diameter").map_or(0, <[f64]>::len);
    match key {
        // With one extruder for several filaments all have its nozzle.
        "nozzle_diameter" if count > 1 && !bambu && c.bool("single_extruder_multi_material") == Some(true) => {
            let other = number(c, key, usize::from(i == 0));
            if (number(c, key, i) - other).abs() > 1e-4 {
                let all = a.ask(NOZZLES, "", "Yes")?;
                if let Some(Value::Floats(v)) = c.get_mut(key).map(|o| &mut o.value) {
                    let value = if all { v[i] } else { other };
                    if all { v.fill(value) } else { v[i] = value }
                }
            }
        }
        "long_retractions_when_cut" if number(c, key, i) == 1. => a.warn(CUT)?,
        "single_extruder_multi_material" if c.bool(key) == Some(false) => {
            put(c, "purge_in_prime_tower", Value::Bool(false));
        }
        "bed_exclude_volume_mode" if c.enumeration(key) == Some(BedExcludeVolumeMode::PerExtruder) => {
            let own = c.strings("extruder_bed_exclude_volumes").unwrap_or_default();
            if own.iter().all(String::is_empty) && count > 0 {
                let shared = c.string("bed_exclude_volumes").unwrap_or_default().to_owned();
                c.insert("extruder_bed_exclude_volumes", Value::Strings(vec![shared; count]));
            }
        }
        "min_layer_height" | "max_layer_height" if bambu && count > 1 => {
            if let Some(Value::Floats(v)) = c.get_mut(key).map(|o| &mut o.value)
                && let Some(&value) = v.get(i)
            {
                v.fill(value);
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The texts asked for and the settings that differ afterwards from the edit alone.
    fn run(edits: &[(&'static str, Value)], types: &[&str], answers: &[bool]) -> (Vec<&'static str>, DynamicConfig) {
        let mut before = DynamicConfig::full_print_config();
        let (key, value) = edits.last().unwrap();
        for (key, value) in &edits[..edits.len() - 1] {
            before.insert(key, value.clone());
        }
        let types = types.iter().map(|t| t.to_string()).collect();
        let ctx = Context {
            global: true,
            bambu: true,
            previous: &before,
            filaments: 2,
            variable: false,
            wrapping: true,
            simple: false,
            types,
        };
        let mut history = vec![];
        let mut texts = vec![];
        loop {
            let mut c = before.clone();
            c.insert(key, value.clone());
            match process(&mut c, key, &ctx, &mut Answers::replay(history.clone())) {
                Ok(()) => return (texts, c),
                Err(prompt) => {
                    texts.push(prompt.text);
                    history.push(answers[history.len()]);
                }
            }
        }
    }
    #[test]
    fn prime_tower_questions_follow_the_other_settings() {
        let smooth = ("timelapse_type", Value::Enum(TimelapseType::Smooth as i32));
        let off = ("enable_prime_tower", Value::Bool(false));
        let (on, clumping) =
            (("enable_prime_tower", Value::Bool(true)), ("enable_wrapping_detection", Value::Bool(true)));
        let several = ("extruder_max_nozzle_count", Value::Ints(vec![1, 6]));
        assert!(run(&[on.clone(), off.clone()], &[], &[]).0.is_empty());
        // Keeping the tower for the timelapse leaves the question about clumping out.
        let all = [on.clone(), smooth.clone(), clumping.clone(), several, off.clone()];
        let (texts, c) = run(&all, &[], &[true, false]);
        assert_eq!((texts, c.bool("enable_prime_tower")), (vec![NOZZLE_CHANGE, SMOOTH_NEEDS_TOWER], Some(true)));
        let (texts, c) = run(&all, &[], &[true, true, true]);
        assert_eq!(texts, [NOZZLE_CHANGE, SMOOTH_NEEDS_TOWER, CLUMPING_NEEDS_TOWER]);
        assert_eq!(c.bool("enable_prime_tower"), Some(false));
        let sparse = ("wipe_tower_no_sparse_layers", Value::Bool(true));
        let (texts, c) = run(&[off, sparse, smooth], &[], &[true, true]);
        assert_eq!(texts, [SMOOTH_AND_SPARSE, SMOOTH_WITHOUT_TOWER]);
        assert_eq!(c.bool("wipe_tower_no_sparse_layers"), Some(false));
        assert_eq!(c.bool("enable_prime_tower"), Some(true));
    }
    #[test]
    fn support_filaments_get_their_recommended_settings() {
        let types = ("filament_type", Value::Strings(vec!["PLA".into(), "PETG".into()]));
        let soluble = ("filament_soluble", Value::Bools(vec![0, 1]));
        let interface = ("support_interface_filament", Value::Int(2));
        let none = [types.clone(), ("filament_is_support", Value::Bools(vec![0, 0])), interface.clone()];
        assert!(run(&none, &["ABS"], &[]).0.is_empty());
        let (texts, c) = run(&none, &["PLA"], &[true]);
        assert_eq!(texts, [SUPPORT_INTERFACE]);
        assert_eq!(c.float("support_top_z_distance"), Some(0.));
        assert_eq!(c.int("support_filament"), Some(0));
        let (texts, c) = run(&[types.clone(), soluble.clone(), interface], &["ABS"], &[true]);
        assert_eq!((texts, c.int("support_filament")), (vec![SOLUBLE_INTERFACE], Some(2)));
        let base = ("support_filament", Value::Int(2));
        let (texts, c) = run(&[types.clone(), base.clone()], &["PLA"], &[false]);
        assert_eq!((texts, c.int("support_filament")), (vec![SUPPORT_BASE], Some(0)));
        assert!(run(&[types, soluble, base], &["PLA"], &[]).0.is_empty());
    }
    #[test]
    fn typed_heights_and_rotations_are_checked() {
        let limits = |v: f64| Value::Floats(vec![v]);
        let limited = [("min_layer_height", limits(0.04)), ("max_layer_height", limits(0.16))];
        let height = |h, answers: &[bool]| {
            let (texts, c) = run(&[&limited[..], &[("layer_height", Value::Float(h))]].concat(), &[], answers);
            (texts.len(), c.float("layer_height").unwrap())
        };
        assert_eq!((height(0.24, &[true]), height(0.24, &[false]), height(0.1, &[])), ((1, 0.16), (1, 0.24), (0, 0.1)));
        let gyroid = ("sparse_infill_pattern", Value::Enum(InfillPattern::Gyroid as i32));
        let turn = |v: &str| ("sparse_infill_rotate_template", Value::String(v.into()));
        let (texts, c) = run(&[gyroid.clone(), turn("0,90")], &[], &[false]);
        assert_eq!((texts.len(), c.string("sparse_infill_rotate_template")), (1, Some("")));
        assert!(run(&[gyroid, turn("0,45"), turn("0,90")], &[], &[]).0.is_empty());
    }
    #[test]
    fn printer_and_filament_values_follow_each_other() {
        let mut c = DynamicConfig::full_print_config();
        c.insert("filament_diameter", Value::Floats(vec![1.75, 2.]));
        c.insert("pellet_flow_coefficient", Value::Floats(vec![0.4157, 0.4157]));
        let mut a = Answers::default();
        filament(&mut c, "filament_diameter", 1, &mut a).unwrap();
        let flow = c.floats("pellet_flow_coefficient").unwrap();
        assert!(flow[0] == 0.4157 && (flow[1] - 1. / std::f64::consts::PI).abs() < 1e-12);
        c.insert("nozzle_diameter", Value::Floats(vec![0.4, 0.4]));
        c.insert("max_layer_height", Value::Floats(vec![0.2, 0.28]));
        printer(&mut c, "max_layer_height", 0, true, &mut a).unwrap();
        assert_eq!(c.floats("max_layer_height"), Some(&[0.2, 0.2][..]));
    }
    #[test]
    fn filament_temperatures_are_compared_with_the_material() {
        let mut c = DynamicConfig::full_print_config();
        c.insert("filament_type", Value::Strings(vec!["ABS".into()]));
        c.insert("nozzle_temperature_range_low", Value::Ints(vec![180]));
        c.insert("nozzle_temperature_range_high", Value::Ints(vec![310]));
        c.insert("nozzle_temperature", Value::Ints(vec![320]));
        c.insert("support_chamber_temp_control", Value::Bool(true));
        c.insert("chamber_temperature", Value::Ints(vec![70]));
        c.insert("chamber_minimal_temperature", Value::Ints(vec![80]));
        let ask = |c: &mut DynamicConfig, key: &str, answers| {
            filament(c, key, 0, &mut Answers::replay(answers)).map_err(|p| p.parts)
        };
        let parts = ask(&mut c, "nozzle_temperature_range_low", vec![]).unwrap_err();
        assert_eq!(parts.len(), 3);
        assert_eq!((&parts[0].1[..], &parts[1].1[0][..]), (&["190".to_owned(), "ABS".to_owned()][..], "300"));
        assert_eq!(ask(&mut c, "nozzle_temperature", vec![]).unwrap_err()[1].1, ["180", "310"]);
        assert_eq!(ask(&mut c, "chamber_temperature", vec![]).unwrap_err()[0].1, ["65"]);
        assert_eq!(ask(&mut c, "chamber_temperature", vec![true]).unwrap_err()[0].1, ["80", "70"]);
        ask(&mut c, "chamber_temperature", vec![true, true]).unwrap();
        assert_eq!(c.ints("chamber_minimal_temperature"), Some(&[70][..]));
        c.insert("nozzle_temperature", Value::Ints(vec![250]));
        ask(&mut c, "nozzle_temperature", vec![]).unwrap();
    }
    #[test]
    fn pressure_advance_models_are_checked_by_line() {
        assert_eq!(invalid_model(""), None);
        assert_eq!(invalid_model(" 0.04 , 3.96,3000\n\n0.033,3.96,10000"), None);
        let line = |model| invalid_model(model).map(|(text, line)| (text.split(": ").nth(1).unwrap(), line));
        assert_eq!(line("0.04,3.96,3000\n0.04,x,1"), Some(("only numbers, commas and dots are allowed", 2)));
        assert_eq!(line("1,2").unwrap().0, "must contain exactly 3 comma-separated values (PA, flow, acceleration)");
        assert_eq!(line("1,,2").unwrap().0, "invalid numeric value");
        assert_eq!(line("2,3,4").unwrap().0, "PA value must be less than 2");
        assert_eq!(line("1,1,4").unwrap().0, "flow value must be greater than PA value");
        assert_eq!(line("1,3,3").unwrap().0, "acceleration value must be greater than flow value");
    }
    #[test]
    fn one_shared_nozzle_keeps_one_diameter() {
        let edit = |answer| {
            let mut c = DynamicConfig::full_print_config();
            c.insert("single_extruder_multi_material", Value::Bool(true));
            c.insert("nozzle_diameter", Value::Floats(vec![0.4, 0.6, 0.4]));
            printer(&mut c, "nozzle_diameter", 1, false, &mut Answers::replay(vec![answer])).unwrap();
            c.floats("nozzle_diameter").unwrap().to_vec()
        };
        assert_eq!((edit(true), edit(false)), (vec![0.6; 3], vec![0.4; 3]));
    }
}
