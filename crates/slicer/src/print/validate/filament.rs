//! Print.cpp and MaterialType.cpp: each temperature must fit every other material.
use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compatibility {
    Compatible,
    HighLowMixed,
    InvalidTemperatureRange,
}
pub fn check_multi_filaments_compatibility(
    types: &[String],
    temps: &[i32],
    lows: &[i32],
    highs: &[i32],
) -> Compatibility {
    use Compatibility::*;
    if types.len() < 2 {
        return Compatible;
    }
    let mut ranges = Vec::with_capacity(types.len());
    for (i, t) in types.iter().enumerate() {
        let (lo, hi) = defaults(t);
        let bound = |v: &[i32], d| v.get(i).copied().filter(|x| *x != 0).unwrap_or(d);
        let (lo, hi) = (bound(lows, lo), bound(highs, hi));
        if lo >= hi {
            return InvalidTemperatureRange;
        }
        ranges.push(lo..=hi)
    }
    for (i, r) in ranges.iter().enumerate() {
        if (0..types.len()).any(|j| i != j && !r.contains(temps.get(j).unwrap_or(&0))) {
            return HighLowMixed;
        }
    }
    Compatible
}
impl Print {
    pub(super) fn check_temperatures(&self, ids: &[u32], by_object: bool, allow: bool, v: &mut Validation) -> Check {
        let c = &self.settings.config;
        let check = |ids: &[u32]| {
            let values = |a: &[i32]| ids.iter().map(|&i| *get_at(a, i as usize)).collect::<Vec<_>>();
            let types = ids.iter().map(|&i| get_at(&c.filament_type, i as usize).clone()).collect::<Vec<_>>();
            check_multi_filaments_compatibility(
                &types,
                &values(&c.nozzle_temperature),
                &values(&c.nozzle_temperature_range_low),
                &values(&c.nozzle_temperature_range_high),
            )
        };
        let result = if by_object {
            let mut result = Compatibility::Compatible;
            for o in &self.objects {
                let n = c.filament_diameter.len();
                let mut used = o.object_filaments(n, self.has_brim());
                if o.has_support_material() {
                    for id in [o.config.support_filament, o.config.support_interface_filament] {
                        if id > 0 && id as usize <= n {
                            used.push(id as u32 - 1)
                        }
                    }
                }
                used.sort_unstable();
                used.dedup();
                result = check(&used);
                if result != Compatibility::Compatible {
                    break;
                }
            }
            result
        } else {
            check(ids)
        };
        const INCOMPATIBLE: &str = "Selected nozzle temperatures are incompatible. Each filament's nozzle temperature must fall within the recommended nozzle temperature range of the other filaments. Otherwise, nozzle clogging or printer damage may occur.";
        const PREFERENCE: &str = "If you still want to print, you can enable the option in Preferences / Control / Slicing / Remove mixed temperature restriction.";
        match result {
            Compatibility::Compatible => (),
            Compatibility::InvalidTemperatureRange => {
                return Err(issue(
                    "Invalid recommended nozzle temperature range. The lower bound must be lower than the upper bound.",
                    "",
                )
                .kind(Kind::Temperature));
            }
            Compatibility::HighLowMixed if allow => v.warn(issue(INCOMPATIBLE, "").kind(Kind::Temperature)),
            Compatibility::HighLowMixed => {
                return Err(issue(format!("{INCOMPATIBLE} {PREFERENCE}"), "").kind(Kind::Temperature));
            }
        }
        Ok(())
    }
}
fn defaults(name: &str) -> (i32, i32) {
    match name {
        "ABS-CF" | "ASA" | "PCTG" => (220, 300),
        "ABS-GF" | "ASA-AERO" => (240, 280),
        "ASA-CF" | "PA6-CF" => (230, 300),
        "ASA-GF" | "PC" => (240, 300),
        "BVOH" | "CoPE" => (190, 240),
        "EVA" => (175, 220),
        "FLEX" => (210, 230),
        "HIPS" | "PLA-AERO" => (220, 270),
        "PA" => (235, 280),
        "PA-CF" => (240, 315),
        "PA-GF" => (240, 290),
        "PA6" | "PA6-GF" | "PC-PBT" | "PPA-CF" => (260, 300),
        "PA11" | "PA11-CF" | "PA11-GF" => (275, 295),
        "PA12" => (250, 270),
        "PA12-CF" => (250, 300),
        "PA12-GF" => (255, 270),
        "PAHT" => (260, 310),
        "PAHT-CF" | "PAHT-GF" => (270, 310),
        "PC-ABS" | "PE-GF" => (230, 270),
        "PC-CF" => (270, 295),
        "PCL" => (130, 170),
        "PE" | "PE-CF" | "TPU" => (175, 260),
        "PEI-1010" => (370, 430),
        "PEI-1010-CF" | "PEI-1010-GF" => (380, 430),
        "PEI-9085" => (350, 390),
        "PEI-9085-CF" => (365, 390),
        "PEI-9085-GF" => (370, 390),
        "PEEK" => (350, 460),
        "PEEK-CF" => (380, 410),
        "PEEK-GF" => (375, 410),
        "PEKK" => (325, 400),
        "PEKK-CF" => (360, 400),
        "PES" => (340, 390),
        "PET" => (200, 290),
        "PET-CF" => (240, 320),
        "PET-GF" => (280, 320),
        "PETG" => (190, 260),
        "PETG-CF" | "TPS" => (230, 290),
        "PETG-GF" => (210, 270),
        "PHA" | "PLA-CF" | "PVB" => (190, 250),
        "PI" => (390, 410),
        "PLA" => (180, 240),
        "POM" | "PP-CF" => (210, 250),
        "PP" => (200, 240),
        "PP-GF" => (220, 260),
        "PPA-GF" => (260, 290),
        "PPS" => (300, 345),
        "PPS-CF" => (295, 350),
        "PPSU" => (360, 420),
        "PSU" => (350, 380),
        "PVA" => (185, 250),
        "PVDF" => (245, 265),
        "SBS" => (195, 250),
        "TPI" => (420, 445),
        _ => (190, 300),
    }
}

// IMEXHelpers.cpp: active tool numbers and the physical extruder map are zero based.
impl Print {
    pub(super) fn check_imex(&self) -> Check {
        use std::collections::BTreeSet;
        let c = &self.settings.config;
        let mode = &self.objects[0].config.imex_parallel_mode;
        if !c.is_imex || mode.is_empty() || mode == "primary" {
            return Ok(());
        }
        let ids = self.filaments(true);
        if ids.iter().any(|&i| c.filament_is_mixed.get(i as usize) == Some(&1)) {
            return Err(issue(
                "Mixed filaments are not supported in IDEX/IQEX parallel modes. Switch this plate to Primary mode.",
                "",
            )
            .at(Target::Print(0)));
        }
        let active = c
            .imex_mode_names
            .iter()
            .position(|s| s == mode)
            .and_then(|i| c.imex_mode_active_tools.get(i))
            .map_or("", String::as_str);
        let active = active.replace(char::is_whitespace, "");
        let tools: Vec<_> = active
            .split(',')
            .filter_map(|s| {
                let (head, role) = s.split_once(':').map_or((s, None), |(head, role)| (head, Some(role)));
                Some((head.parse::<i32>().ok().filter(|&h| h >= 0)?, role))
            })
            .collect();
        let primary =
            tools.iter().find(|t| t.1 == Some("P")).or_else(|| tools.iter().find(|t| t.1.is_none())).map(|t| t.0);
        let map = &c.physical_extruder_map;
        let mut routed = BTreeSet::new();
        for &id in &ids {
            if let Some(&head) = map.get(id as usize)
                && !routed.insert(head)
            {
                return Err(issue(
                    "Multi-color prints in IDEX/IQEX parallel modes require each filament to have its own dedicated physical extruder. Two or more of the active filaments are routed to the same physical head via the printer's physical extruder map (an MMU/AFC manifold), which the slaved gantry cannot follow.",
                    "",
                ));
            }
        }
        let heads =
            |set: &BTreeSet<i32>, sep: &str| set.iter().map(|h| format!("T{}", h + 1)).collect::<Vec<_>>().join(sep);
        if ids.len() > 1 {
            let Some(p) = primary else {
                return Err(issue(
                    "The active IDEX/IQEX mode does not define a primary tool, so multi-color printing cannot be scheduled. Open the printer settings IDEX/IQEX Modes editor and assign a Primary role to one tool.",
                    "",
                ));
            };
            let per = c.imex_tools_per_gantry.max(1);
            let mut gantries = BTreeSet::new();
            let mut colors = BTreeSet::new();
            for (h, role) in tools {
                if h >= 64 {
                    continue;
                }
                gantries.insert(h / per);
                if h / per == p / per && role == Some("S") {
                    colors.insert(h);
                }
            }
            if gantries.len() < 2 {
                return Err(issue(
                    "Multi-color in this mode isn't a parallel-print scenario — all of the active tools sit on a single gantry, so there's no second gantry being copied or mirrored to. Switch the plate to Primary mode for multi-color printing on a single gantry, or define an IDEX/IQEX mode that includes tools on a second gantry.",
                    "",
                ));
            }
            if colors.is_empty() {
                return Err(issue(
                    "Multi-color prints in IDEX/IQEX parallel modes require a Span tool on the primary's gantry — without one, the mode doesn't declare a within-gantry multicolor partner. Either reduce the print to a single filament, switch to Primary mode, or open the printer settings IDEX/IQEX Modes editor and mark a tool on the primary's gantry as Span.",
                    "",
                ));
            }
            colors.insert(p);
            for id in ids {
                let h = if map.is_empty() { id as i32 } else { map.get(id as usize).copied().unwrap_or(-1) };
                if !colors.contains(&h) {
                    let text = if h < 0 {
                        "In this Span mode, colors are printed only by %1%, but filament %2% isn't routed to any tool. Use filaments routed to %1%, or switch this plate to Primary mode."
                    } else {
                        "In this Span mode, colors are printed only by %1%, but filament %2% is routed to T%3%. Use filaments routed to %1%, or switch this plate to Primary mode."
                    };
                    return Err(issue(
                        text.replace("%1%", &heads(&colors, "/"))
                            .replace("%2%", &(id + 1).to_string())
                            .replace("%3%", &(h + 1).to_string()),
                        "",
                    ));
                }
            }
        }
        if let Some(p) = primary
            && !map.is_empty()
            && !routed.contains(&p)
        {
            let text = if routed.is_empty() {
                "IDEX/IQEX mode \"%1%\" prints with T%2%, but none of this plate's filaments are on a configured tool. Assign a filament loaded on T%2%, or switch this plate to Primary mode."
            } else {
                "IDEX/IQEX mode \"%1%\" prints with T%2%, but this plate's filaments are on %3%. Assign a filament loaded on T%2%, or switch this plate to Primary mode."
            };
            return Err(issue(
                text.replace("%2%", &(p + 1).to_string()).replace("%3%", &heads(&routed, ", ")).replace("%1%", mode),
                "",
            )
            .at(Target::Print(0)));
        }
        Ok(())
    }
}

/// Print.hpp FilamentTempType. Unknown materials are neutral.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilamentTempType {
    High,
    Low,
    Compatible,
    Undefined,
}

pub fn is_filaments_compatible(types: &[FilamentTempType]) -> bool {
    !(types.contains(&FilamentTempType::High) && types.contains(&FilamentTempType::Low))
}
pub fn get_compatible_filament_type(types: &[FilamentTempType]) -> FilamentTempType {
    use FilamentTempType::*;
    match (types.contains(&High), types.contains(&Low)) {
        (true, false) => High,
        (false, true) => Low,
        _ => Compatible,
    }
}
