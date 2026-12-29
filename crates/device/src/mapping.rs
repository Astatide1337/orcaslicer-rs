//! Filament mapping from DeviceCore/DevMapping.cpp. The caller supplies decoded
//! AMS slots and their bindings, leaving transport and discovery to the device.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filament {
    pub id: i32,
    pub material: String,
    pub filament_id: String,
    pub rgba: [u8; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Station {
    Ams,
    AmsLite,
    AmsLiteMixed,
    N3f,
    N3s,
    External,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tray {
    pub station: Station,
    pub ams: i32,
    pub slot: i32,
    pub extruders: [bool; 2],
    pub ready: bool,
    pub loaded: bool,
    pub filament: Filament,
    pub color: String,
    pub ctype: i32,
    pub colors: Vec<String>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct MappingOptions {
    pub ams: [bool; 2],
    pub external: [bool; 2],
    pub prefer_ams: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Assignment {
    pub id: i32,
    pub tray_id: i32,
    pub ams_id: String,
    pub slot_id: String,
    pub material: String,
    pub filament_id: String,
    pub color: String,
    pub ctype: i32,
    pub colors: Vec<String>,
    pub distance: f32,
}

#[derive(Clone, Default)]
struct Candidate<'a> {
    reported_id: i32,
    tray: Option<&'a Tray>,
    distance: f32,
}

impl Candidate<'_> {
    fn material(&self) -> &str {
        self.tray.map_or("", |tray| &tray.filament.material)
    }

    fn filament_id(&self) -> &str {
        self.tray.map_or("", |tray| &tray.filament.filament_id)
    }

    fn assign(&self, result: &mut Assignment, tray_id: i32) {
        result.tray_id = tray_id;
        result.distance = self.distance;
        if let Some(tray) = self.tray {
            result.ams_id = tray.ams.to_string();
            result.slot_id = if tray.station == Station::External { "0".into() } else { tray.slot.to_string() };
            result.material.clone_from(&tray.filament.material);
            result.filament_id.clone_from(&tray.filament.filament_id);
            result.color.clone_from(&tray.color);
            result.ctype = tray.ctype;
            result.colors.clone_from(&tray.colors);
        } else {
            result.material.clear();
            result.filament_id.clear();
        }
    }
}

fn tray_index(tray: &Tray) -> i32 {
    match tray.station {
        Station::External => tray.ams,
        Station::AmsLiteMixed => 24i32.wrapping_add(tray.slot),
        Station::N3s => tray.ams.wrapping_add(tray.slot),
        _ => tray.ams.wrapping_mul(4).wrapping_add(tray.slot),
    }
}

/// Reports whether upstream had any input filaments and returns their ordered
/// assignments. The upstream exclusion loop has no effect on selection.
pub fn ams_filament_mapping(sliced: &[Filament], trays: &[Tray], options: MappingOptions) -> (i32, Vec<Assignment>) {
    if sliced.is_empty() {
        return (-1, Vec::new());
    }
    let mut candidates = BTreeMap::new();
    let mut has_ams = [false; 2];
    let mut sorted: Vec<_> = trays.iter().collect();
    sorted.sort_by_key(|tray| (tray.ams.to_string(), tray.slot.to_string()));
    for tray in sorted.iter().copied().filter(|tray| tray.station != Station::External) {
        let mut eligible = false;
        for (i, has_ams) in has_ams.iter_mut().enumerate() {
            if options.ams[i] && tray.extruders[i] {
                *has_ams = true;
                eligible = true;
            }
        }
        if eligible {
            let id = tray_index(tray);
            let candidate = if tray.ready {
                Candidate { reported_id: id, tray: Some(tray), distance: 0.0 }
            } else {
                Candidate::default()
            };
            candidates.entry(id).or_insert(candidate);
        }
    }
    for tray in trays.iter().filter(|tray| tray.station == Station::External) {
        let i = match tray.ams {
            255 => 0,
            254 => 1,
            _ => continue,
        };
        if options.external[i] && !(has_ams[i] && options.prefer_ams) {
            let id = tray_index(tray);
            candidates.entry(id).or_insert(Candidate { reported_id: id, tray: Some(tray), distance: 0.0 });
        }
    }
    let ordered: Vec<_> = candidates
        .values()
        .map(|c| (c.reported_id, c.material(), c.tray.map_or([255; 4], |tray| tray_rgba(&tray.color))))
        .collect();
    let row_ids: Vec<_> = ordered.iter().map(|(id, _, _)| *id).collect();
    let scores: Vec<Vec<_>> = sliced
        .iter()
        .map(|filament| {
            ordered
                .iter()
                .map(|(_, material, color)| {
                    (filament.material == *material)
                        .then(|| if filament.rgba[3] != color[3] { 999_999.0 } else { distance(filament.rgba, *color) })
                })
                .collect()
        })
        .collect();
    let mut result: Vec<_> = sliced
        .iter()
        .map(|f| Assignment {
            id: f.id,
            tray_id: -1,
            ams_id: String::new(),
            slot_id: String::new(),
            material: f.material.clone(),
            filament_id: f.filament_id.clone(),
            color: String::new(),
            ctype: 0,
            colors: Vec::new(),
            distance: 0.0,
        })
        .collect();
    let mut picked_sources = BTreeSet::new();
    let mut picked_targets = BTreeSet::new();
    for _ in 0..sliced.len() {
        let mut best: Option<(usize, usize, f32)> = None;
        for (i, row) in scores.iter().enumerate() {
            if picked_sources.contains(&i) {
                continue;
            }
            for (j, score) in row.iter().enumerate() {
                let Some(cost) = *score else { continue };
                if picked_targets.contains(&j) {
                    if cost < 0.0001 {
                        best = Some((i, j, cost));
                        candidates.entry(j as i32).or_default().distance = cost;
                    }
                } else {
                    pick(&mut candidates, sliced, &mut best, i, j, cost);
                }
            }
            if best.is_none() {
                for (j, score) in row.iter().enumerate() {
                    if let Some(cost) = *score {
                        pick(&mut candidates, sliced, &mut best, i, j, cost);
                    }
                }
            }
        }
        if let Some((i, j, _)) = best {
            if let Some(tray) = candidates.get(&row_ids[j]) {
                tray.assign(&mut result[i], row_ids[j]);
            }
            picked_sources.insert(i);
            picked_targets.insert(j);
        }
    }
    if let Some((&index, tray)) =
        candidates.first_key_value().filter(|(index, _)| candidates.len() == 1 && matches!(**index, 254 | 255))
    {
        for result in result.iter_mut().filter(|result| result.tray_id < 0) {
            tray.assign(result, index);
        }
    }
    // Upstream validation resets the first invalid assignment, then returns.
    for result in &mut result {
        if result.tray_id < 0 {
            break;
        }
        if !matches!(result.ams_id.as_str(), "254" | "255")
            && !candidates.get(&result.tray_id).and_then(|c| c.tray).is_some_and(|tray| tray.loaded)
        {
            result.tray_id = -1;
            break;
        }
    }
    (0, result)
}

fn pick(
    candidates: &mut BTreeMap<i32, Candidate<'_>>,
    sliced: &[Filament],
    best: &mut Option<(usize, usize, f32)>,
    source: usize,
    target: usize,
    cost: f32,
) {
    if best.is_none_or(|(_, _, best_cost)| best_cost > cost) {
        *best = Some((source, target, cost));
        candidates.entry(target as i32).or_default().distance = cost;
    } else if let Some((best_source, best_target, best_cost)) = *best
        && best_cost == cost
        && sliced[best_source].filament_id != candidates.entry(best_target as i32).or_default().filament_id()
        && sliced[source].filament_id == candidates.entry(target as i32).or_default().filament_id()
    {
        *best = Some((source, target, cost));
    }
}

fn tray_rgba(color: &str) -> [u8; 4] {
    if color.len() != 8 {
        return [255; 4];
    }
    let mut result = [0; 4];
    for (pair, out) in color.as_bytes().chunks_exact(2).zip(&mut result) {
        let Some(value) = std::str::from_utf8(pair).ok().and_then(|pair| u8::from_str_radix(pair, 16).ok()) else {
            break;
        };
        *out = value;
    }
    result
}

fn lab([r, g, b, _]: [u8; 4]) -> [f32; 3] {
    let pivot = |n: u8| {
        let n = f64::from(n);
        ((if n > 0.04045 { ((n + 0.055) / 1.055).powf(2.4) } else { n / 12.92 }) * 100.0) as f32
    };
    let [r, g, b] = [r, g, b].map(pivot);
    let pivot_xyz = |n: f64| if n > 0.008856 { n.cbrt() } else { 7.787 * n + 16.0 / 116.0 };
    let x = pivot_xyz(f64::from(0.412453 * r + 0.357580 * g + 0.180423 * b) / 95.047);
    let y = pivot_xyz(f64::from(0.212671 * r + 0.715160 * g + 0.072169 * b) / 100.0);
    let z = pivot_xyz(f64::from(0.019334 * r + 0.119193 * g + 0.950227 * b) / 108.883);
    [(116.0 * y - 16.0) as f32, (500.0 * (x - y)) as f32, (200.0 * (y - z)) as f32]
}

fn distance(a: [u8; 4], b: [u8; 4]) -> f32 {
    let [al, aa, ab] = lab(a);
    let [bl, ba, bb] = lab(b);
    let [l, a, b] = [al - bl, aa - ba, ab - bb].map(f64::from);
    (l * l + a * a + b * b).sqrt() as f32
}
