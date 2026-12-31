//! `OG_CustomCtrl`: where the parts of a row of settings are, and the rows with several settings.
use crate::{
    look::{self, Look},
    widgets::{self, Edit, Field},
};
use eframe::egui::*;
use orca_config::defs::OptionDef;
use orca_i18n::Language;

/// Several settings in one row.
pub struct Line {
    tab: &'static str,
    pub label: &'static str,
    pub tooltip: &'static str,
    pub wiki: &'static str,
    /// The settings, with a name for those which have another one here.
    pub options: &'static [(&'static str, &'static str)],
}
const fn line(
    tab: &'static str,
    label: &'static str,
    tooltip: &'static str,
    wiki: &'static str,
    options: &'static [(&'static str, &'static str)],
) -> Line {
    Line { tab, label, tooltip, wiki, options }
}
const BED: &str = "material_temperatures#bed";
static LINES: [Line; 19] = [
    line(
        "Process",
        "Overhang speed",
        "This is the speed for various overhang degrees. Overhang degrees are expressed as a percentage of line width. 0 speed means no slowing down for the overhang degree range and wall speed is used",
        "speed_settings_overhang_speed#speed",
        &[
            ("overhang_1_4_speed", ""),
            ("overhang_2_4_speed", ""),
            ("overhang_3_4_speed", ""),
            ("overhang_4_4_speed", ""),
        ],
    ),
    line(
        "Process",
        "Bridge",
        "Set speed for external and internal bridges",
        "",
        &[("bridge_speed", ""), ("internal_bridge_speed", "")],
    ),
    line(
        "Filament",
        "Recommended nozzle temperature",
        "Recommended nozzle temperature range of this filament. 0 means not set",
        "",
        &[("nozzle_temperature_range_low", ""), ("nozzle_temperature_range_high", "")],
    ),
    line(
        "Filament",
        "Chamber temperature",
        "Target chamber temperature, and the minimal chamber temperature at which printing should start",
        "material_temperatures#print-chamber-temperature",
        &[("chamber_temperature", "Target"), ("chamber_minimal_temperature", "Minimal")],
    ),
    line(
        "Filament",
        "Nozzle",
        "Nozzle temperature when printing",
        "material_temperatures#nozzle",
        &[("nozzle_temperature_initial_layer", ""), ("nozzle_temperature", "")],
    ),
    line(
        "Filament",
        "Cool Plate (SuperTack)",
        "Bed temperature when the Cool Plate SuperTack is installed. A value of 0 means the filament does not support printing on the Cool Plate SuperTack.",
        BED,
        &[("supertack_plate_temp_initial_layer", ""), ("supertack_plate_temp", "")],
    ),
    line(
        "Filament",
        "Cool Plate",
        "This is the bed temperature when the Cool Plate is installed. A value of 0 means the filament does not support printing on the Cool Plate.",
        BED,
        &[("cool_plate_temp_initial_layer", ""), ("cool_plate_temp", "")],
    ),
    line(
        "Filament",
        "Textured Cool Plate",
        "This is the bed temperature when the Textured Cool Plate is installed. A value of 0 means the filament does not support printing on the Textured Cool Plate.",
        BED,
        &[("textured_cool_plate_temp_initial_layer", ""), ("textured_cool_plate_temp", "")],
    ),
    line(
        "Filament",
        "Engineering Plate",
        "This is the bed temperature when the engineering plate is installed. A value of 0 means the filament does not support printing on the Engineering Plate.",
        BED,
        &[("eng_plate_temp_initial_layer", ""), ("eng_plate_temp", "")],
    ),
    line(
        "Filament",
        "Smooth PEI Plate / High Temp Plate",
        "This is the bed temperature when the Smooth PEI Plate/High Temperature Plate is installed. A value of 0 means the filament does not support printing on the Smooth PEI Plate/High Temp Plate.",
        BED,
        &[("hot_plate_temp_initial_layer", ""), ("hot_plate_temp", "")],
    ),
    line(
        "Filament",
        "Textured PEI Plate",
        "This is the bed temperature when the Textured PEI Plate is installed. A value of 0 means the filament does not support printing on the Textured PEI Plate.",
        BED,
        &[("textured_plate_temp_initial_layer", ""), ("textured_plate_temp", "")],
    ),
    line(
        "Filament",
        "Min fan speed threshold",
        "The part cooling fan will run at the minimum fan speed when the estimated layer time is longer than the threshold value. When the layer time is shorter than the threshold, the fan speed will be interpolated between the minimum and maximum fan speed according to layer printing time.",
        "material_cooling#material-part-cooling-fan",
        &[("fan_min_speed", ""), ("fan_cooling_layer_time", "")],
    ),
    line(
        "Filament",
        "Max fan speed threshold",
        "The part cooling fan will run at maximum speed when the estimated layer time is shorter than the threshold value.",
        "material_cooling#material-part-cooling-fan",
        &[("fan_max_speed", ""), ("slow_down_layer_time", "")],
    ),
    line(
        "Filament",
        "During print",
        "",
        "material_cooling#during-print",
        &[("activate_air_filtration_during_print", ""), ("during_print_exhaust_fan_speed", "")],
    ),
    line(
        "Filament",
        "Complete print",
        "",
        "material_cooling#complete-print",
        &[("activate_air_filtration_on_completion", ""), ("complete_print_exhaust_fan_speed", "")],
    ),
    line(
        "Printer",
        "Fan speed-up time",
        "Start the fan this number of seconds earlier than its target start time (you can use fractional seconds). It assumes infinite acceleration for this time estimation, and will only take into account G1 and G0 moves (arc fitting is unsupported).\nIt won't move fan commands from custom G-code (they act as a sort of 'barrier').\nIt won't move fan commands into the start G-code if the 'only custom start G-code' is activated.\nUse 0 to deactivate.",
        "printer_basic_information_cooling_fan#fan-speed-up-time",
        &[("fan_speedup_time", ""), ("fan_speedup_overhangs", "")],
    ),
    line(
        "Printer",
        "Resonance Avoidance Speed",
        "",
        "printer_motion_ability#resonance-avoidance",
        &[("min_resonance_avoidance_speed", ""), ("max_resonance_avoidance_speed", "")],
    ),
    line(
        "Printer",
        "Frequency",
        "The frequency of the anti-vibration signal will correspond to the natural frequency of the frame.",
        "printer_motion_ability#input-shaping",
        &[("input_shaping_freq_x", ""), ("input_shaping_freq_y", "")],
    ),
    line(
        "Printer",
        "Damping",
        "Damping ratio for the input shaping filter.",
        "printer_motion_ability#input-shaping",
        &[("input_shaping_damp_x", ""), ("input_shaping_damp_y", "")],
    ),
];
/// The row that a setting shares with others.
pub fn shared(tab: &str, key: &str) -> Option<&'static Line> {
    LINES.iter().find(|line| line.tab == tab && line.options.iter().any(|o| o.0 == key))
}
/// The width of the names of a group.
pub fn width(tab: &str, page: &str) -> f32 {
    if tab == "Process" && page == "Speed" { 180. } else { 240. }
}
/// Where the parts of a setting are.
#[derive(Clone, Copy)]
pub struct Place {
    pub undo: Rect,
    pub field: Rect,
}
/// The left end of the names in a row.
pub const LEFT: f32 = 34.;
const FIELD: Vec2 = vec2(144., 33.);
/// The fields of the sidebar are lower than those of a window.
fn size(sidebar: bool) -> Vec2 {
    vec2(FIELD.x, if sidebar { 27. } else { FIELD.y })
}
/// The sidebar has the arrow before the field, a window behind it.
pub fn place(at: Pos2, sidebar: bool) -> Place {
    let left = if sidebar { at.x - 17. } else { at.x + FIELD.x + 2. };
    let undo = Rect::from_center_size(pos2(left + 8., at.y + size(sidebar).y / 2.), Vec2::splat(16.));
    Place { undo, field: Rect::from_min_size(at, size(sidebar)) }
}
/// The texts that have the whole width of a window.
fn wide(key: &str) -> bool {
    matches!(
        key,
        "bed_exclude_area"
            | "bed_exclude_volumes"
            | "thumbnails"
            | "extruder_printable_area"
            | "extruder_bed_exclude_volumes"
    ) || key.starts_with("compatible_")
}
/// The place of a setting that is wider than most of them.
pub fn widen(key: &str, row: Rect, mut place: Place) -> Place {
    if wide(key) {
        place.field.max.x = place.field.left() + (row.width() - 333.).max(FIELD.x);
    } else if point(key) {
        place.field.max.x += FIELD.x + 3.;
    } else {
        return place;
    }
    place.undo = Rect::from_center_size(place.field.right_center() + vec2(10., 0.), Vec2::splat(16.));
    place
}
/// `PointCtrl`: a setting with a box for X and one for Y.
pub fn point(key: &str) -> bool {
    matches!(key, "best_object_pos" | "bed_mesh_min" | "bed_mesh_max" | "extruder_offset")
}
/// Takes the room of a row with one setting, and what is before its name: the room of its name and the place of the setting.
pub fn single(ui: &mut Ui, sidebar: bool, (width, extra): (f32, f32), check: bool, text: &str) -> (Rect, Rect, Place) {
    let font = FontId::proportional(look::TEXT);
    let wraps = ui.painter().layout_no_wrap(text.into(), font, Color32::BLACK).size().x > width;
    let height = if wraps { 50. } else { 33. - f32::from(u8::from(check || sidebar)) };
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let start = (LEFT + extra + width + if sidebar { 16. } else { -3. }).min(row.width() - FIELD.x).max(0.);
    let name = Rect::from_min_max(
        row.min + vec2(LEFT, 0.),
        pos2(row.left() + (LEFT + extra + width).min(start), row.bottom()),
    );
    let at = pos2(row.left() + start, row.center().y - size(sidebar).y / 2.);
    (row, name, place(at.round(), sidebar))
}
/// The height of the box of a text with several lines, and whether its row has a name.
pub fn text_box(def: &OptionDef) -> Option<(f32, bool)> {
    match def.key {
        "filename_format" => Some((48., true)),
        "file_start_gcode" => Some((96., false)),
        "notes" | "filament_notes" | "printer_notes" => Some((300., false)),
        "small_area_infill_flow_compensation_model" | "adaptive_pressure_advance_model" => Some((180., true)),
        _ => (def.is_code || def.multiline).then_some((180., false)),
    }
}
/// Draws a row with several settings: which was edited, and how.
pub fn draw(
    ui: &mut Ui,
    cat: &Language,
    line: &Line,
    (sidebar, width): (bool, f32),
    fields: &[Field],
    draft: &mut Option<(Id, String)>,
) -> Option<(usize, Edit)> {
    let label = cat.tr(line.label);
    let n = fields.len() as f32;
    let (row, name, mut at) = if sidebar {
        let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28. * n + 4.), Sense::hover());
        let name = Rect::from_min_size(row.min + vec2(LEFT, 0.), vec2(width, row.height()));
        (row, name, row.min + vec2(LEFT + width + 16., 0.))
    } else {
        let (row, name, one) = single(ui, false, (width, 0.), false, label);
        (row, name, one.field.min)
    };
    let ui = &mut ui.new_child(UiBuilder::new().max_rect(row));
    let colour = fields.first()?.colour();
    widgets::name(ui, name, label, colour, line.wiki, cat.tr(line.tooltip));
    let mut out = None;
    let soft = Look::of(ui).soft;
    let font = FontId::proportional(look::TEXT);
    for (i, field) in fields.iter().enumerate() {
        let own = line.options.iter().find(|o| o.0 == field.def.key).map_or("", |o| o.1);
        let own = cat.tr(if own.is_empty() { field.def.label } else { own });
        if sidebar {
            let end = pos2(at.x + FIELD.x + 5., at.y + 14.);
            ui.painter().text(end, Align2::LEFT_CENTER, own, font.clone(), soft);
        } else {
            let start = pos2(at.x + if i == 0 { 4. } else { 0. }, at.y + FIELD.y / 2.);
            ui.painter().text(start, Align2::LEFT_CENTER, own, font.clone(), soft);
            at.x = start.x + 114.;
        }
        let edit = ui.push_id(i, |ui| field.draw_at(ui, draft, None, "", place(at, sidebar)));
        out = out.or(edit.inner.map(|edit| (i, edit)));
        at += if sidebar { vec2(0., 28.) } else { vec2(FIELD.x + 29., 0.) };
    }
    out
}
