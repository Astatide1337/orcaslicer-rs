//! Filament advisories from the SelectMachine print-start checks.

/// Reports whether a filament is mapped across both installed extruders.
pub fn warns_cross_extruder(normal_print: bool, extruder_count: usize, mapped_filaments: &[Vec<Option<i32>>]) -> bool {
    normal_print
        && extruder_count == 2
        && mapped_filaments.iter().any(|nozzles| {
            let mut ids = nozzles.iter().flatten();
            ids.next().is_some_and(|first| ids.any(|id| id != first))
        })
}

/// Accepts firmware filament IDs. A transport that uses other IDs can resolve
/// them before calling this check.
pub fn is_stringing_prone_filament(id: &str, diameter: f32) -> bool {
    if diameter >= 0.5 {
        matches!(id, "GFA11" | "GFU00")
    } else if diameter >= 0.3 {
        matches!(id, "GFA11" | "GFU90" | "GFU00" | "GFU02" | "GFU98")
    } else {
        false
    }
}

pub fn warns_smart_blob_auto(
    normal_print: bool,
    detection: Option<(bool, i32)>,
    filament_ids: &[String],
    nozzle_diameters: &[f64],
) -> bool {
    normal_print
        && detection.is_some_and(|(supported, value)| supported && value != 2)
        && filament_ids
            .iter()
            .any(|id| nozzle_diameters.iter().any(|&diameter| is_stringing_prone_filament(id, diameter as f32)))
}
