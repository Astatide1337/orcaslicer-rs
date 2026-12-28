//! Custom G-code queries used by the writer and settings dialog.
pub fn reserved_tags(text: &str, max: usize, bbl: bool) -> Vec<&str> {
    let tags = if bbl {
        [
            " FEATURE: ",
            " WIPE_START",
            " WIPE_END",
            " LAYER_HEIGHT: ",
            " LINE_WIDTH: ",
            " CHANGE_LAYER",
            " COLOR_CHANGE",
            " PAUSE_PRINTING",
            " CUSTOM_GCODE",
        ]
    } else {
        [
            "TYPE:",
            "WIPE_START",
            "WIPE_END",
            "HEIGHT:",
            "WIDTH:",
            "LAYER_CHANGE",
            "COLOR_CHANGE",
            "PAUSE_PRINT",
            "CUSTOM_GCODE",
        ]
    };
    let common = [
        "_GP_FIRST_LINE_M73_PLACEHOLDER",
        "_GP_LAST_LINE_M73_PLACEHOLDER",
        "_GP_ESTIMATED_PRINTING_TIME_PLACEHOLDER",
        "_GP_TOTAL_LAYER_NUMBER_PLACEHOLDER",
        " MANUAL_TOOL_CHANGE ",
        "_DURING_PRINT_EXHAUST_FAN",
        " WIPE_TOWER_START",
        " WIPE_TOWER_END",
        " PA_CHANGE:",
        "@PRINT_TIME_TOTAL_SEC@",
        "@PRINT_TIME_DAY@",
        "@PRINT_TIME_HOUR@",
        "@PRINT_TIME_MINUTE@",
        "@PRINT_TIME_SEC@",
        "@USED_FILAMENT_LENGTH@",
        "@NORMAL_PRINT_TIME@",
        "@SILENT_PRINT_TIME@",
        "@TOTAL_WEIGHT@",
        "@TOTAL_COST@",
        "@TOTAL_WIPE_TOWER_COST@",
        "@TOTAL_WIPE_TOWER_FILAMENT@",
    ];
    text.split(['\r', '\n'])
        .filter_map(|l| l.trim_start_matches([' ', '\t']).strip_prefix(';'))
        .filter(|l| tags.iter().chain(&common).any(|t| l.starts_with(t)))
        .take(max.max(1))
        .collect()
}
fn complete_lines(s: &str) -> impl DoubleEndedIterator<Item = &str> {
    s.rsplit_once('\n').map_or("", |x| x.0).split('\n')
}
pub fn last_filament(s: &str) -> Option<u8> {
    complete_lines(s).rev().find_map(|l| l.trim_matches(' ').strip_prefix('T')?.parse().ok().filter(|&id| id != 255))
}
fn coordinate<'a>(line: &'a str, axis: &str, min: usize) -> Option<&'a str> {
    let l = line.trim_start_matches(' ').trim_end_matches(';').trim_end_matches(' ');
    if l.len() <= min || !["G0 ", "G1 ", "G2 ", "G3 "].iter().any(|p| l.starts_with(p)) {
        return None;
    }
    let word = l.split_once(axis)?.1.split([' ', '\t', '\r', ';', '\0']).next()?;
    // The original parser bounds the field by sizeof(c_str()) on x86-64.
    (word.len() <= 8 && !word.starts_with('+')).then_some(word)
}
pub fn last_z(s: &str) -> Option<f64> {
    complete_lines(s).rev().find_map(|l| coordinate(l, " Z", 4)?.parse().ok())
}
pub fn last_position(s: &str, pos: &mut [f32; 3]) -> bool {
    let mut changed = false;
    for (v, axis) in pos.iter_mut().zip([" X", " Y", " Z"]) {
        if let Some(n) = complete_lines(s).rev().find_map(|l| coordinate(l, axis, 5)?.parse().ok()) {
            *v = n;
            changed = true;
        }
    }
    changed
}
