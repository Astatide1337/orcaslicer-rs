//! ColorDecomposeRecipe.cpp. Iterate the same pairs, triples and ratio grid,
//! retaining the first candidate at an equal CIE76 distance.
use orca_config::mixer::blend_color_multi;
use serde::Deserialize;

#[derive(Clone, Copy)]
pub struct Filament<'a> {
    pub slot: u32,
    pub color: &'a str,
    pub material: &'a str,
    pub mixed: bool,
}

#[derive(Debug, PartialEq)]
pub struct Component {
    pub slot: u32,
    pub color: String,
    pub ratio: i32,
    pub base: String,
}

#[derive(Debug, PartialEq)]
pub struct Recipe {
    pub color: String,
    pub components: Vec<Component>,
}

pub fn rgb(hex: &str) -> Option<[u8; 3]> {
    let hex = hex.strip_prefix('#')?.get(..6)?;
    let byte = |i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

fn lab(rgb: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = rgb.map(|v| {
        let v = f64::from(v) / 255.;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    let [x, y, z] = [
        (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047,
        0.2126729 * r + 0.7151522 * g + 0.0721750 * b,
        (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883,
    ]
    .map(|v| if v > 216. / 24389. { v.cbrt() } else { (24389. / 27. * v + 16.) / 116. });
    [116. * y - 16., 500. * (x - y), 200. * (y - z)]
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub fn material_matches(a: &str, b: &str) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && (a == b || a.strip_suffix(" Basic") == Some(b) || b.strip_suffix(" Basic") == Some(a))
}

// libstdc++ partitions above 16 entries before its final insertion sort.
// Equal distances can straddle the eighth entry, so preserve that partition order.
fn ranked(candidates: &mut [(Filament<'_>, f64)]) {
    if candidates.len() > 16 {
        let middle = candidates.len() / 2;
        let last = candidates.len() - 1;
        let [a, b, c] = [candidates[1].1, candidates[middle].1, candidates[last].1];
        let pivot = if a < b {
            if b < c {
                middle
            } else if a < c {
                last
            } else {
                1
            }
        } else if a < c {
            1
        } else if b < c {
            last
        } else {
            middle
        };
        candidates.swap(0, pivot);
        let pivot = candidates[0].1;
        let (mut left, mut right) = (1, candidates.len());
        loop {
            while candidates[left].1 < pivot {
                left += 1;
            }
            right -= 1;
            while pivot < candidates[right].1 {
                right -= 1;
            }
            if left >= right {
                break;
            }
            candidates.swap(left, right);
            left += 1;
        }
        let (low, high) = candidates.split_at_mut(left);
        ranked(low);
        ranked(high);
    } else {
        candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
    }
}

pub fn recommend(target: [u8; 3], filaments: &[Filament<'_>], material: &str) -> Option<Recipe> {
    let target_lab = lab(target);
    let all: Vec<_> = filaments.iter().filter(|f| !f.mixed).filter_map(|&f| Some((f, rgb(f.color)?))).collect();
    let mut candidates: Vec<_> =
        all.iter().copied().filter(|(f, _)| material.is_empty() || material_matches(f.material, material)).collect();
    let component =
        |f: Filament<'_>, ratio| Component { slot: f.slot, color: f.color.into(), ratio, base: String::new() };
    if let Some((f, _)) = candidates.iter().find(|(_, color)| *color == target) {
        return Some(Recipe { color: f.color.into(), components: vec![component(*f, 100)] });
    }
    if candidates.len() < 2 {
        candidates = all;
    }
    let mut candidates: Vec<_> = candidates.into_iter().map(|(f, c)| (f, distance(target_lab, lab(c)))).collect();
    if candidates.len() > 8 {
        ranked(&mut candidates);
        candidates.truncate(8);
    }
    let mut best = None;
    let mut score = f64::MAX;
    for (i, &(a, _)) in candidates.iter().enumerate() {
        for (j, &(b, _)) in candidates.iter().enumerate().skip(i + 1) {
            let mut colors = vec![a.color.into(), b.color.into()];
            let mut evaluate = |colors: &[String], slots: &[Filament<'_>], ratios: &[i32]| {
                let color = blend_color_multi(colors, ratios);
                let Some(rgb) = rgb(&color) else { return };
                let delta = distance(target_lab, lab(rgb));
                if delta < score {
                    score = delta;
                    best = Some(Recipe {
                        color,
                        components: slots.iter().zip(ratios).map(|(&f, &w)| component(f, w)).collect(),
                    });
                }
            };
            for w in (20..=80).step_by(5) {
                evaluate(&colors, &[a, b], &[w, 100 - w]);
            }
            for &(c, _) in &candidates[j + 1..] {
                colors.push(c.color.into());
                for w in (20..=60).step_by(5) {
                    for v in (20..=80 - w).step_by(5) {
                        evaluate(&colors, &[a, b, c], &[w, v, 100 - w - v]);
                    }
                }
                colors.pop();
            }
        }
    }
    best
}

#[derive(Clone, Deserialize)]
struct StandardFile {
    entries: Vec<Standard>,
}

#[derive(Clone, Deserialize)]
pub struct Standard {
    mode: String,
    material: String,
    components: Vec<Base>,
    ratios: Vec<i32>,
    measured_rgb: String,
    measured_lab: Option<[f64; 3]>,
}

#[derive(Clone, Deserialize)]
struct Base {
    key: String,
    rgb: String,
}

pub fn standards(json: &str) -> Vec<Standard> {
    serde_json::from_str::<StandardFile>(json).map_or_else(|_| vec![], |file| file.entries)
}

pub fn standard(entries: &[Standard], target: [u8; 3], mode: &str, material: &str) -> Option<Recipe> {
    let target = lab(target);
    let mut best = None;
    for require_match in [true, false] {
        let mut score = f64::MAX;
        for entry in entries {
            let entry_mode = if matches!(entry.mode.as_str(), "RGBY" | "RYBW") { "RYBW" } else { "CMYW" };
            if entry_mode != mode
                || material_matches(&entry.material, material) != require_match
                || entry.components.len() < 2
                || entry.components.len() != entry.ratios.len()
                || entry.measured_rgb.is_empty()
            {
                continue;
            }
            let Some(measured) = entry.measured_lab.or_else(|| rgb(&entry.measured_rgb).map(lab)) else { continue };
            let delta = distance(target, measured);
            if delta < score {
                score = delta;
                best = Some(entry);
            }
        }
        if best.is_some() {
            break;
        }
    }
    let entry = best?;
    Some(Recipe {
        color: entry.measured_rgb.clone(),
        components: entry
            .components
            .iter()
            .zip(&entry.ratios)
            .map(|(base, &ratio)| Component { slot: 0, color: base.rgb.clone(), ratio, base: base.key.clone() })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_target_uses_first_eligible_filament() {
        let f = Filament { slot: 1, color: "#123456", material: "PLA", mixed: true };
        let mut filaments = [f, Filament { slot: 2, mixed: false, ..f }, Filament { slot: 3, mixed: false, ..f }];
        let exact = |filaments: &[Filament<'_>], material| recommend([18, 52, 86], filaments, material);
        assert_eq!(exact(&filaments, "PLA Basic").unwrap().components[0].slot, 2);
        filaments[1].material = "PETG";
        assert_eq!(exact(&filaments, "PLA Basic").unwrap().components[0].slot, 3);
    }

    #[test]
    fn equally_close_standard_recipes_keep_file_order_within_material() {
        let mut entries = standards(
            r##"{"entries":[
            {"mode":"CMYW","material":"PETG","components":[{"key":"A","rgb":"#FF0000"},{"key":"B","rgb":"#FFFFFF"}],"ratios":[20,80],"measured_rgb":"#FF0000"},
            {"mode":"CMYW","material":"PLA Basic","components":[{"key":"C","rgb":"#00FF00"},{"key":"D","rgb":"#FFFFFF"}],"ratios":[35,65],"measured_rgb":"#00FF00"}
        ]}"##,
        );
        entries.push(Standard { ratios: vec![55, 45], ..entries[1].clone() });
        let result = standard(&entries, [255, 0, 0], "CMYW", "PLA").unwrap();
        assert_eq!(result.components[0].ratio, 35);
        assert_eq!(result.components[0].base, "C");
    }
}
