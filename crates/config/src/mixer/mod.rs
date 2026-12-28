//! Mixed filament slot and gradient operations from FilamentMixer.cpp.
mod color;
mod model;
use crate::{
    DynamicConfig,
    cxx::{integer, scan_f64},
};
pub use color::*;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Debug, Clone, Copy)]
pub struct GradientAnchor {
    pub x: f64,
    pub y: f64,
    pub m_in: f64,
    pub m_out: f64,
}
fn number(s: &str) -> Option<f64> {
    let s = s.trim_ascii_start();
    let (x, _) = scan_f64(s.as_bytes()).or_else(|| scan_f64(s.split(['e', 'E']).next()?.as_bytes()))?;
    if x.is_infinite() && !s.trim_start_matches(['+', '-']).to_ascii_lowercase().starts_with("inf") || x.is_subnormal()
    {
        None
    } else {
        Some(x)
    }
}
pub fn compute_pchip_default_tangents(p: &[GradientAnchor]) -> Vec<f64> {
    let n = p.len();
    let mut m = vec![0.; n];
    if n < 2 {
        return m;
    }
    let slopes: Vec<_> = p.windows(2).map(|a| (a[1].y - a[0].y) / (a[1].x - a[0].x).max(1e-12)).collect();
    m[0] = slopes[0];
    m[n - 1] = slopes[n - 2];
    for i in 1..n - 1 {
        m[i] = 0.5 * (slopes[i - 1] + slopes[i])
    }
    for (i, &d) in slopes.iter().enumerate() {
        if d == 0. {
            m[i] = 0.;
            m[i + 1] = 0.;
            continue;
        }
        let a = m[i] / d;
        let b = m[i + 1] / d;
        let s = a * a + b * b;
        if s > 9. {
            let tau = 3. / s.sqrt();
            m[i] = tau * a * d;
            m[i + 1] = tau * b * d
        }
    }
    m
}
pub fn parse_gradient_curve(s: &str) -> Vec<GradientAnchor> {
    let mut points: Vec<_> = s
        .split('|')
        .filter_map(|p| {
            let f: Vec<_> = p.split(',').collect();
            if !matches!(f.len(), 2 | 4) {
                return None;
            }
            let tangent = |i: usize| f.get(i).and_then(|v| number(v)).filter(|x| x.is_finite()).unwrap_or(f64::NAN);
            let x = number(f[0])?;
            let y = number(f[1])?;
            Some(GradientAnchor {
                x: if x.is_nan() { 1. } else { x.clamp(0., 1.) },
                y: if y.is_nan() { 0.9 } else { y.clamp(0.1, 0.9) },
                m_in: tangent(2),
                m_out: tangent(3),
            })
        })
        .collect();
    if points.len() < 2 {
        points.clear()
    }
    points.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
    points
}
pub fn serialize_gradient_curve(p: &[GradientAnchor]) -> String {
    let tangent =
        |v: f64| if v.is_finite() { format!("{v:.4}").chars().take(31).collect::<String>() } else { String::new() };
    p.iter()
        .map(|a| {
            let mut s = format!("{:.4},{:.4}", a.x, a.y);
            if a.m_in.is_finite() || a.m_out.is_finite() {
                s += &format!(",{},{}", tangent(a.m_in), tangent(a.m_out))
            }
            s
        })
        .collect::<Vec<_>>()
        .join("|")
}
pub fn sample_gradient_curve(p: &[GradientAnchor], t: f64) -> f64 {
    if p.len() < 2 {
        return 0.5;
    }
    if t <= p[0].x {
        return p[0].y;
    }
    let last = p[p.len() - 1];
    if t >= last.x {
        return last.y;
    }
    let m = compute_pchip_default_tangents(p);
    for (i, w) in p.windows(2).enumerate() {
        let (a, b) = (w[0], w[1]);
        if t > b.x {
            continue;
        }
        let h = (b.x - a.x).max(1e-12);
        let u = (t - a.x) / h;
        let u2 = u * u;
        let u3 = u2 * u;
        let left = if a.m_out.is_finite() { a.m_out } else { m[i] };
        let right = if b.m_in.is_finite() { b.m_in } else { m[i + 1] };
        return ((2. * u3 - 3. * u2 + 1.) * a.y
            + (u3 - 2. * u2 + u) * h * left
            + (-2. * u3 + 3. * u2) * b.y
            + (u3 - u2) * h * right)
            .clamp(0.1, 0.9);
    }
    last.y
}
pub fn sanitize_mixed_gradient_curve_array(v: &mut [String]) {
    for s in v {
        if parse_gradient_curve(s).is_empty() {
            s.clear()
        }
    }
}
pub fn parse_mixed_components(s: &str) -> Vec<u32> {
    s.split(',').filter_map(integer).filter(|v| (0..=i32::MAX as i64).contains(v)).map(|v| v as u32).collect()
}
pub fn parse_mixed_ratios(s: &str, n: usize) -> Vec<f64> {
    let mut v: Vec<_> = s.split(',').filter_map(number).filter(|v| *v > 0.).collect();
    if v.len() != n {
        return vec![1. / n as f64; n];
    }
    let sum = v.iter().sum::<f64>();
    if (sum - 1.).abs() > 1e-6 {
        for x in &mut v {
            *x /= sum
        }
    }
    v
}
pub fn format_mixed_components(ids: &[u32]) -> String {
    ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}
pub fn format_mixed_ratios(weights: &[i32]) -> String {
    let sum = weights.iter().sum::<i32>();
    let total = if sum <= 0 { 100 } else { sum };
    weights.iter().map(|v| format!("{:.4}", *v as f32 / total as f32)).collect::<Vec<_>>().join(",")
}
const MIX: &str = "filament_is_mixed";
const COMP: &str = "filament_mixed_components";
const RATIO: &str = "filament_mixed_sublayer_ratios";
const GRAD: &str = "filament_mixed_gradient";
const RANGE: &str = "filament_mixed_gradient_range";
const CURVE: &str = "filament_mixed_gradient_curve";
pub fn has_any_mixed_filament(flags: &[u8]) -> bool {
    flags.iter().any(|v| *v != 0)
}
fn on(flags: &[u8], i: usize) -> bool {
    flags.get(i).is_some_and(|v| *v != 0)
}
fn text(v: &[String], i: usize) -> &str {
    v.get(i).map_or("", String::as_str)
}
impl DynamicConfig {
    pub fn find_fixed_mixed_filament(&self, ids: &[u32], weights: &[i32]) -> Option<usize> {
        let components = format_mixed_components(ids);
        let ratios = format_mixed_ratios(weights);
        let c = self.strings(COMP)?;
        let r = self.strings(RATIO)?;
        self.bools(MIX)?.iter().enumerate().position(|(i, &v)| {
            v != 0
                && !on(self.bools(GRAD).unwrap_or_default(), i)
                && c.get(i) == Some(&components)
                && r.get(i) == Some(&ratios)
        })
    }
    pub fn expand_mixed_filament_ids(&self, ids: &[i32]) -> Vec<i32> {
        let ids = ids.iter().filter(|i| **i > 0).map(|&i| i as u32 - 1).collect::<Vec<_>>();
        expand_mixed_filaments(&ids, self.bools(MIX).unwrap_or_default(), self.strings(COMP).unwrap_or_default())
            .into_iter()
            .map(|v| v as i32 + 1)
            .collect()
    }
    pub fn validate_mixed_filament_params(&self) -> BTreeMap<String, String> {
        let strings = |k| self.strings(k).unwrap_or_default();
        validate_mixed_filament_params(
            self.bools(MIX).unwrap_or_default(),
            strings(COMP),
            strings(RATIO),
            self.bools(GRAD).unwrap_or_default(),
            strings(RANGE),
            strings(CURVE),
        )
    }
}
pub fn check_mixed_filament_integrity(flags: &[u8], c: &[String], physical: usize) -> Vec<usize> {
    (0..flags.len())
        .filter(|&i| {
            on(flags, i) && {
                let v = parse_mixed_components(text(c, i));
                v.len() < 2 || v.iter().any(|x| *x == 0 || *x as usize > physical)
            }
        })
        .collect()
}
pub fn expand_mixed_filaments(ids: &[u32], flags: &[u8], c: &[String]) -> Vec<u32> {
    let mut out = BTreeSet::new();
    for &id in ids {
        let i = id as usize;
        if on(flags, i) && i < c.len() {
            out.extend(parse_mixed_components(&c[i]).into_iter().filter_map(|x| x.checked_sub(1)))
        } else {
            out.insert(id);
        }
    }
    out.into_iter().collect()
}
pub fn expand_mixed_slots_in_unprintables(sets: &mut [BTreeSet<i32>], flags: &[u8], c: &[String]) {
    for set in sets {
        let ids = set.iter().map(|&x| x as u32).collect::<Vec<_>>();
        *set = expand_mixed_filaments(&ids, flags, c).into_iter().map(|v| v as i32).collect()
    }
}
pub fn remap_mixed_components_on_delete(flags: &[u8], c: &mut [String], deleted: u32) {
    for (i, s) in c.iter_mut().enumerate() {
        if on(flags, i) {
            let mut v = parse_mixed_components(s);
            for x in &mut v {
                if *x == deleted {
                    *x = 0
                } else if *x > deleted {
                    *x -= 1
                }
            }
            *s = format_mixed_components(&v)
        }
    }
}
pub fn check_mixed_filament_type_consistency(flags: &[u8], c: &[String], types: &[String]) -> Vec<usize> {
    (0..flags.len())
        .filter(|&i| {
            if !on(flags, i) {
                return false;
            }
            let mut first = "";
            for id in parse_mixed_components(text(c, i)) {
                if let Some(t) = types.get(id.wrapping_sub(1) as usize) {
                    if first.is_empty() {
                        first = t
                    } else if first != t {
                        return true;
                    }
                }
            }
            false
        })
        .collect()
}
pub fn try_parse_mixed_components_strict(s: &str) -> Result<Vec<u32>, String> {
    if s.is_empty() {
        return Err("empty component list".into());
    }
    let mut v = vec![];
    for t in s.split_terminator(',') {
        if t.is_empty() {
            return Err("empty component index".into());
        }
        let x = integer(t).ok_or_else(|| format!("invalid component index \"{t}\""))?;
        if x < 1 {
            return Err(format!("component index must be >= 1 (got {t})"));
        }
        v.push(x as u32)
    }
    if v.len() < 2 {
        return Err(format!("at least 2 components required (got {})", v.len()));
    }
    let mut seen = BTreeSet::new();
    for &x in &v {
        if !seen.insert(x) {
            return Err(format!("duplicate component index {x}"));
        }
    }
    Ok(v)
}
pub fn try_parse_mixed_ratios_strict(s: &str, n: usize) -> Result<(), String> {
    if s.is_empty() {
        return Ok(());
    }
    let mut count = 0;
    for t in s.split_terminator(',') {
        if t.is_empty() {
            return Err("empty ratio value".into());
        }
        let x = number(t).ok_or_else(|| format!("invalid ratio \"{t}\""))?;
        if x <= 0. || x.is_nan() {
            return Err(format!("ratio must be positive (got {t})"));
        }
        count += 1
    }
    if count != n {
        return Err(format!("the ratio count must match the component count: expected {n}, got {count}"));
    }
    Ok(())
}
/// `sscanf(s, "%f,%f")`: whatever follows the second number does not matter.
pub fn scan_gradient_range(s: &str) -> Option<[f32; 2]> {
    let b = s.trim_ascii_start();
    let (a, n) = scan_f64(b.as_bytes())?;
    let b = number(b[n..].strip_prefix(',')?)?;
    Some([a as f32, b as f32])
}
pub fn validate_gradient_range_strict(s: &str) -> Result<(), String> {
    if s.is_empty() {
        return Ok(());
    }
    let Some(v) = scan_gradient_range(s) else {
        return Err("expected two comma-separated floats, e.g. \"0.10,0.90\"".into());
    };
    if v.iter().all(|&x| x > 0. && x < 1.) { Ok(()) } else { Err("start and end ratios must be in (0, 1)".into()) }
}
pub fn validate_mixed_filament_params(
    flags: &[u8],
    c: &[String],
    ratios: &[String],
    gradient: &[u8],
    ranges: &[String],
    curves: &[String],
) -> BTreeMap<String, String> {
    let mut errors = BTreeMap::<String, String>::new();
    let grad = has_any_mixed_filament(gradient);
    let curve = curves.iter().any(|s| !s.is_empty());
    if !has_any_mixed_filament(flags) {
        if grad || c.iter().chain(ratios).any(|s| !s.is_empty()) {
            errors.insert(MIX.into(), "must be set when mixed filament parameters are specified".into());
        }
        return errors;
    }
    let n = flags.len();
    let physical = flags.iter().filter(|x| **x == 0).count();
    let mut add = |k: &str, msg: String| {
        let v = errors.entry(k.into()).or_default();
        if !v.is_empty() {
            v.push_str("; ")
        }
        v.push_str(&msg)
    };
    for (key, len, required) in [
        (COMP, c.len(), true),
        (RATIO, ratios.len(), true),
        (GRAD, gradient.len(), grad),
        (RANGE, ranges.len(), grad),
        (CURVE, curves.len(), curve),
    ] {
        if required && len != n {
            add(key, format!("array size {len} does not match filament slot count {n}"))
        }
    }
    for i in 0..n {
        if !on(flags, i) {
            continue;
        }
        let slot = i + 1;
        let mut report = |k: &str, msg: &str| add(k, format!("slot {slot}: {msg}"));
        let ids = match try_parse_mixed_components_strict(text(c, i)) {
            Ok(ids) => ids,
            Err(e) => {
                report(COMP, &e);
                continue;
            }
        };
        for &id in &ids {
            let j = id as usize;
            if j > physical {
                report(COMP, &format!("component {id} out of range (max physical filament index is {physical})"));
                break;
            }
            if j == slot {
                report(COMP, "cannot reference itself as a component");
                break;
            }
            if on(flags, j.wrapping_sub(1)) {
                report(COMP, &format!("component {id} references a mixed filament slot"));
                break;
            }
        }
        if let Err(e) = try_parse_mixed_ratios_strict(text(ratios, i), ids.len()) {
            report(RATIO, &e)
        }
        if on(gradient, i) {
            if ids.len() != 2 {
                report(GRAD, "gradient requires exactly 2 components")
            }
            if let Err(e) = validate_gradient_range_strict(text(ranges, i)) {
                report(RANGE, &e)
            }
            let s = text(curves, i);
            if !s.is_empty() && parse_gradient_curve(s).is_empty() {
                report(CURVE, "invalid curve (need at least 2 valid control points)")
            }
        }
    }
    errors
}
