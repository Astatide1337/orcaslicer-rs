//! IMEXHelpers.cpp and GCode.cpp. Mode tables use physical tools, while
//! temperatures and pressure advance are indexed by logical filament slots.
use orca_slicer::print::Print;
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Mode {
    pub offset: [f64; 2],
    pub name: String,
    pub index: i32,
    pub script: String,
    pub heads: Vec<(i32, Option<usize>)>,
}

// std::stoi accepts a numeric prefix.
fn number(token: &str) -> Option<i32> {
    let digits = token.trim_start_matches(['+', '-']);
    let end = token.len() - digits.len() + digits.bytes().take_while(u8::is_ascii_digit).count();
    token[..end].parse().ok()
}

impl Mode {
    pub fn new(print: &Print) -> Self {
        let c = &print.settings.config;
        if !c.is_imex {
            return Self::default();
        }
        let o = &print.objects[0].config;
        let mut name = o.imex_parallel_mode.as_str();
        let find = |name: &str| c.imex_mode_names.iter().position(|v| v == name);
        let tools = |name: &str| find(name).and_then(|i| c.imex_mode_active_tools.get(i)).map_or("", String::as_str);
        if name.is_empty() || tools(name).is_empty() {
            name = "primary"
        }
        let index = find(name);
        let script = index.and_then(|i| c.imex_mode_gcodes.get(i)).cloned().unwrap_or_default();
        let mut mode = Self {
            offset: if name == "primary" { [0.; 2] } else { zone_center(print, tools(name)) },
            name: name.to_owned(),
            index: index.unwrap_or(0) as i32,
            script,
            heads: vec![],
        };
        if !mode.parallel() {
            return mode;
        }
        let overrides: BTreeMap<_, _> = o
            .imex_head_filament_map
            .replace(|c: char| c.is_ascii_whitespace(), "")
            .split(',')
            .filter_map(|pair| {
                let (head, slot) = pair.split_once(':')?;
                let (head, slot) = (number(head)?, number(slot)?);
                ((0..64).contains(&head) && (1..=64).contains(&slot)).then(|| (head, slot as usize - 1))
            })
            .collect();
        let map = &c.physical_extruder_map;
        for token in tools(name).replace(|c: char| c.is_ascii_whitespace(), "").split(',') {
            let Some(head) = number(token).filter(|h| (0..64).contains(h)) else { continue };
            let slot = overrides
                .get(&head)
                .copied()
                .filter(|&s| s < map.len())
                .or_else(|| map.iter().position(|&h| h == head))
                .or_else(|| (map.is_empty() && head == 0).then_some(0));
            mode.heads.push((head, slot))
        }
        mode
    }
    pub fn parallel(&self) -> bool {
        !self.name.is_empty() && self.name != "primary"
    }
    pub fn suppress_initial(&self, count: i32) -> bool {
        self.parallel() && count <= 1
    }
}

// IMEXZones.cpp. Only occupied rows/columns divide the plate. A spanning
// primary can drive all heads of another gantry as one full-width zone.
fn zone_center(print: &Print, tools: &str) -> [f64; 2] {
    use orca_config::enums::ImexToolLayout::*;
    use std::collections::BTreeSet;
    let c = &print.settings.config;
    let cols = c.imex_tools_per_gantry.max(1);
    let rows = c.imex_gantry_count.max(1);
    if !c.imex_firmware_managed_zones || (rows == 1 && cols == 1) || c.printable_area.is_empty() {
        return [0.; 2];
    }
    let stripped = tools.replace(|ch: char| ch.is_ascii_whitespace(), "");
    let tokens: Vec<_> = stripped
        .split(',')
        .filter_map(|token| {
            let head = number(token).filter(|v| (0..64).contains(v))?;
            Some((head, token.split_once(':').map(|(_, suffix)| suffix)))
        })
        .collect();
    let primary = tokens.iter().find(|t| t.1 == Some("P")).or_else(|| tokens.iter().find(|t| t.1.is_none()));
    let Some(&(primary, _)) = primary.filter(|t| t.0 < rows.saturating_mul(cols)) else { return [0.; 2] };
    let pos = |head: i32| {
        [
            if matches!(c.imex_tool_layout, FrontRight | RearRight) { cols - 1 - head % cols } else { head % cols },
            if matches!(c.imex_tool_layout, RearLeft | RearRight) { rows - 1 - head / cols } else { head / cols },
        ]
    };
    let p = pos(primary);
    let span = tokens.iter().any(|&(h, r)| h / cols == primary / cols && r == Some("S"));
    let mut axes = [BTreeSet::from([p[0]]), BTreeSet::from([p[1]])];
    let mut split = [false; 2];
    for &(head, role) in &tokens {
        if head == primary || head / cols >= rows || matches!(role, Some("P" | "S")) {
            continue;
        }
        let same = || tokens.iter().filter(|t| t.0 / cols == head / cols);
        let aggregate = span
            && head / cols != primary / cols
            && same().count() >= 2
            && same().all(|t| (t.1 == Some("M")) == (role == Some("M")));
        let cell = pos(head);
        for i in 0..2 {
            axes[i].insert(cell[i]);
            split[i] |= cell[i] != p[i] && (i == 1 || !aggregate);
        }
    }
    let [min, max] = crate::placeholders::bounds(c.printable_area.iter().copied());
    [0, 1].map(|i| {
        if !split[i] {
            return (min[i] + max[i]) * 0.5;
        }
        let k = axes[i].range(..p[i]).count() as f64;
        let w = (max[i] - min[i]) / axes[i].len() as f64;
        ((min[i] + k * w) + (min[i] + (k + 1.) * w)) * 0.5
    })
}

pub(crate) fn heater(c: &orca_config::static_config::PrintConfig, slot: usize) -> i32 {
    if c.is_imex
        && let Some(&head) = c.physical_extruder_map.get(slot)
    {
        head
    } else {
        slot as i32
    }
}
