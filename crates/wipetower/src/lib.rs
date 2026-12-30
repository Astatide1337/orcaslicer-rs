//! OrcaSlicer GCode/WipeTowerEstimate.cpp and the shared sizing routines
//! from GCode/WipeTower.cpp and GCode/WipeTower2.cpp.
use orca_config::{
    DynamicConfig, Value,
    enums::{ConfigEnum, GCodeFlavor, PrimeVolumeMode, PrintSequence, TimelapseType, WipeTowerType, WipeTowerWallType},
    mixer::{expand_mixed_filaments, has_any_mixed_filament},
};
use orca_geometry::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    f64::consts::{FRAC_PI_4, PI},
};

#[derive(Default, Debug, Clone, Copy)]
pub struct Footprint {
    pub width: f64,
    pub depth: f64,
    pub height: f64,
    pub brim_width: f64,
}

fn option(c: &DynamicConfig, k: &str) -> Option<Value> {
    c.get(k).map(|x| x.value.clone()).or_else(|| c.def().get(k).map(|d| d.default_option().value))
}
fn number(c: &DynamicConfig, k: &str) -> f64 {
    match option(c, k) {
        Some(Value::Float(x) | Value::Percent(x)) => x,
        _ => 0.,
    }
}
fn choice<T: ConfigEnum>(c: &DynamicConfig, k: &str, fallback: T) -> T {
    if let Some(Value::Enum(x)) = option(c, k) { T::from_i32(x).unwrap_or(fallback) } else { fallback }
}
fn smooth(c: &DynamicConfig) -> bool {
    choice(c, "timelapse_type", TimelapseType::Traditional) == TimelapseType::Smooth
}
/// WipeTower.cpp: flush_planner_queue_command.
pub fn flush_planner_queue_command(flavor: GCodeFlavor) -> &'static str {
    if flavor == GCodeFlavor::Klipper { "M400\n" } else { "G4 S0\n" }
}

/// WipeTower.cpp: wait_command. Klipper takes whole milliseconds.
pub fn wait_command(flavor: GCodeFlavor, seconds: f32) -> String {
    if flavor == GCodeFlavor::Klipper {
        format!("G4 P{}\n", (seconds * 1000.).round() as i32)
    } else {
        format!("G4 S{seconds:.3}\n")
    }
}

pub fn prime_tower_is_printed(
    c: &DynamicConfig,
    sequence: PrintSequence,
    used: usize,
    instances: usize,
    mixed: bool,
) -> bool {
    c.bool("enable_prime_tower") == Some(true)
        && (used == 0
            || smooth(c)
            || c.bool("enable_wrapping_detection") == Some(true)
            || !((used == 1 && !mixed) || (sequence == PrintSequence::ByObject && instances > 1)))
}
pub fn resolve_type(c: &DynamicConfig) -> WipeTowerType {
    if c.string("printer_model").is_some_and(|s| s.starts_with("Bambu Lab")) {
        WipeTowerType::Type1
    } else {
        choice(c, "wipe_tower_type", WipeTowerType::Type2)
    }
}
pub fn limit_depth(height: f32) -> f32 {
    let mut prev = (5., 5.);
    if height <= prev.0 {
        return prev.1;
    }
    for (h, d) in [(100., 20.), (250., 40.), (350., 60.)] {
        if height < h {
            return prev.1 + (height - prev.0) / (h - prev.0) * (d - prev.1);
        }
        prev = (h, d);
    }
    60.
}
pub fn auto_brim(height: f32) -> f32 {
    if height < 100. { height / 100. * 8. } else { 8. }
}
const EDGE: f32 = (1. - FRAC_PI_4) as f32;
pub fn brim_width(width: f32, nozzle: f32, first: f32, type2: bool) -> f32 {
    let spacing = nozzle * 1.25 - first * EDGE;
    if width <= 0. || spacing as f64 <= EPSILON {
        return width;
    }
    let loops = ((width + spacing / 2.) / spacing) as i32;
    loops as f32 * spacing + if type2 { 0. } else { spacing / 2. }
}

fn at<T: Copy>(xs: &[T], i: usize, fallback: T) -> T {
    xs.get(i).or_else(|| xs.first()).copied().unwrap_or(fallback)
}
fn semm(c: &DynamicConfig) -> bool {
    c.bool("purge_in_prime_tower") == Some(true) && c.bool("single_extruder_multi_material") == Some(true)
}
pub fn wipe_volumes(c: &DynamicConfig) -> Vec<Vec<f32>> {
    let raw = c.floats("flush_volumes_matrix").unwrap_or_default();
    let mut count = c.floats("nozzle_diameter").unwrap_or_default().len().max(1);
    let mut n = (((raw.len() / count) as f64).sqrt() + EPSILON) as usize;
    if n * n * count != raw.len() {
        count = 1;
        n = ((raw.len() as f64).sqrt() + EPSILON) as usize;
    }
    let mut matrix = vec![vec![0f32; n]; n];
    if semm(c) {
        for g in 0..count {
            let scale = at(c.floats("flush_multiplier").unwrap_or_default(), g, 1.);
            for (i, x) in matrix.iter_mut().flatten().enumerate() {
                *x = x.max((raw[g * n * n + i] as f32 as f64 * scale) as f32)
            }
        }
    }
    let minimum = c.floats("filament_minimal_purge_on_wipe_tower").unwrap_or_default();
    for row in &mut matrix {
        for (i, x) in row.iter_mut().enumerate() {
            *x = x.max(at(minimum, i, 0.) as f32)
        }
    }
    matrix
}
pub fn semm_volume(c: &DynamicConfig, filaments: usize) -> f32 {
    let m = wipe_volumes(c);
    if m.is_empty() {
        return 0.;
    }
    let sum = m.iter().map(|row| row.iter().copied().fold(0., f32::max)).sum::<f32>();
    ((sum * filaments as f32 / m.len() as f32) as f64 * 0.6) as f32
}

struct Purge {
    category: i32,
    volume: f32,
    diameter: f32,
    change: f32,
}
fn blocks(purges: &[Purge], width: f32, h: f32, nozzle: f32, spacing: f32) -> f32 {
    let pw = nozzle * 1.25;
    let nc = nozzle_change_width(nozzle);
    let line = width - 2. * pw;
    if purges.is_empty() || (h as f64) < EPSILON || (nozzle as f64) < EPSILON || line as f64 <= EPSILON {
        return 0.;
    }
    let area = |w: f32| h * (w - h * EDGE);
    let extra = (spacing - 1.) * pw;
    let mut totals = BTreeMap::new();
    for p in purges {
        let depth = (p.volume / area(pw) / line).ceil() * (pw + extra);
        let (sum, min, count) = totals.entry(p.category).or_insert((0f32, depth, 0));
        *sum += depth;
        *min = min.min(depth);
        *count += 1;
        if p.change as f64 > EPSILON {
            let filament = PI as f32 * p.diameter * p.diameter / 4.;
            let length = p.change * filament / area(nc);
            *sum += (length / (width - nc - pw)).ceil() * (nc + extra)
        }
    }
    totals.values().fold(pw, |total, &(sum, min, count)| total + if count == purges.len() { sum - min } else { sum })
}
fn rib_side(width: f32, depth: f32, rib: f32, extra: f32, height: f32) -> f32 {
    if (width as f64) < EPSILON || (depth as f64) < EPSILON {
        return 0.;
    }
    let diag = (width * width + depth * depth).sqrt();
    let mut length = diag;
    if depth as f64 + EPSILON < (limit_depth(height) as f64) {
        length = length.max(limit_depth(height) * std::f32::consts::SQRT_2);
    }
    length = diag.max(length + extra);
    let w = rib.min(width.min(depth) / 2.);
    let per_side = ((length - diag) / 2. + w / 2.) / std::f32::consts::SQRT_2;
    width.max(depth) + 2. * per_side
}

pub fn footprint(c: &DynamicConfig, kind: WipeTowerType, slots: &[u32], mut layer: f64, height: f64) -> Footprint {
    let mut result = Footprint { height, ..Default::default() };
    let expanded;
    let ids = if let (Some(Value::Bools(flags)), Some(Value::Strings(parts))) =
        (option(c, "filament_is_mixed"), option(c, "filament_mixed_components"))
        && has_any_mixed_filament(&flags)
    {
        expanded = expand_mixed_filaments(slots, &flags, &parts);
        &expanded[..]
    } else {
        slots
    };
    let n = ids.len();
    let wrapping = c.bool("enable_wrapping_detection") == Some(true);
    if n == 0 || layer < EPSILON || (n < 2 && !smooth(c) && !wrapping) {
        return result;
    }
    let value = |k| number(c, k);
    let first = value("initial_layer_print_height");
    if first > EPSILON {
        layer = layer.min(first)
    }
    let type1 = kind == WipeTowerType::Type1;
    let width = value("prime_tower_width");
    let prime = value("prime_volume");
    let spacing = value(if type1 { "prime_tower_infill_gap" } else { "wipe_tower_extra_spacing" }) / 100.;
    let floats = |k| match option(c, k) {
        Some(Value::Floats(v)) => v,
        _ => vec![],
    };
    let ints = |k| match option(c, k) {
        Some(Value::Ints(v)) => v,
        _ => vec![],
    };
    let nozzles = floats("nozzle_diameter");
    let nozzle = at(&nozzles, 0, 0.4) as f32;
    let dual = nozzles.len() == 2;
    let lengths = floats("filament_change_length");
    let diameters = floats("filament_diameter");
    let count = if n == 1 {
        0
    } else if dual {
        n
    } else {
        n - 1
    };
    let mut volume = prime * count as f64;
    if dual {
        let max = |v: &[f64], fallback| v.iter().copied().reduce(f64::max).unwrap_or(fallback);
        let diameter = max(&diameters, 1.75);
        volume += max(&lengths, 0.) * PI * diameter * diameter / 4. * (n / 2) as f64;
    }
    if semm(c) {
        volume = semm_volume(c, n) as f64;
    }
    let mut purges = vec![];
    if type1 && n > 1 {
        let saving = choice(c, "prime_volume_mode", PrimeVolumeMode::Default) == PrimeVolumeMode::Saving;
        let categories = ints("filament_adhesiveness_category");
        let map = ints("filament_map");
        let primes = floats("filament_prime_volume");
        let mut tools = BTreeSet::new();
        let mut longest = 0;
        for (i, &id) in ids.iter().enumerate() {
            let f = id as usize;
            purges.push(Purge {
                volume: if saving { 15. } else { at(&primes, f, prime) as f32 },
                diameter: at(&diameters, f, 1.75) as f32,
                category: at(&categories, f, 0),
                change: 0.,
            });
            if dual {
                tools.insert(at(&map, f, 1));
                if at(&lengths, f, 0.) > at(&lengths, ids[longest] as usize, 0.) {
                    longest = i
                }
            }
        }
        if tools.len() > 1 {
            purges[longest].change = (at(&lengths, ids[longest] as usize, 0.) * (tools.len() - 1) as f64) as f32;
        }
    }
    let min = limit_depth(height as f32) as f64;
    let idle = if type1 && wrapping && !smooth(c) { 10. } else { min };
    let pw = nozzle * 1.25;
    let depth = |w| blocks(&purges, w, layer as f32, nozzle, spacing as f32);
    if choice(c, "wipe_tower_wall_type", WipeTowerWallType::Rectangle) == WipeTowerWallType::Rib {
        let (x, y) = if purges.is_empty() {
            let side = if !type1 && volume > EPSILON { (volume / layer * spacing).sqrt() } else { idle };
            (side as f32, side as f32)
        } else if width < EPSILON || (nozzle as f64) < EPSILON {
            (0., 0.)
        } else {
            let x = ((depth(width as f32) * width as f32).sqrt() / pw).ceil() * pw;
            (x, depth(x))
        };
        result.width = rib_side(
            x,
            y,
            value("wipe_tower_rib_width") as f32,
            value("wipe_tower_extra_rib_length") as f32,
            height as f32,
        ) as f64;
        result.depth = result.width;
    } else {
        result.width = width;
        result.depth = if type1 {
            if purges.is_empty() { idle } else { (min + pw as f64).max(depth(width as f32) as f64) }
        } else {
            let mut d = volume / (layer * width);
            if !semm(c) {
                d *= spacing
            }
            min.max(d)
        };
    }
    let brim = value("prime_tower_brim_width");
    result.brim_width = brim_width(
        if brim < 0. { auto_brim(height as f32) } else { brim as f32 },
        nozzle,
        if first > EPSILON { first } else { layer } as f32,
        !type1,
    ) as f64;
    result
}

pub fn cone_base(width: f64, height: f64, depth: f64, angle: f64) -> (f64, f64) {
    let r = (PI * (angle / 2.) / 180.).tan() * height;
    let w = 0.66 * width;
    let diag = (w / 2.).hypot(depth / 2.);
    let mut scale = 1.;
    if r > diag {
        let t = (r - diag) * (0.5 * depth / diag);
        let tan = depth / w;
        scale = (w / 2. + t / tan + t * tan) / (w / 2.);
    }
    (r, scale)
}
pub fn outline(c: &DynamicConfig, kind: WipeTowerType, f: Footprint, scale: Scale) -> Polygon {
    let Footprint { width: w, depth: d, height: h, .. } = f;
    let p = |x, y| Point::new_scale(scale, x, y);
    let body = Polygon::new(vec![p(0., 0.), p(w, 0.), p(w, d), p(0., d)]);
    let angle = number(c, "wipe_tower_cone_angle");
    if kind != WipeTowerType::Type2
        || choice(c, "wipe_tower_wall_type", WipeTowerWallType::Rectangle) != WipeTowerWallType::Cone
        || angle <= EPSILON
        || h <= EPSILON
        || w <= EPSILON
        || d <= EPSILON
    {
        return body;
    }
    let (r, x) = cone_base(w, h, d, angle);
    if r <= EPSILON {
        return body;
    }
    let mut ellipse = vec![];
    let mut a = 0f64;
    while a < 2. * PI {
        ellipse.push(p(w / 2. + r * (a.cos() / x), d / 2. + r * a.sin()));
        a += PI / 20.;
    }
    union(&vec![body.clone(), Polygon::new(ellipse)]).into_iter().next().unwrap_or(body)
}
pub fn nearest_clear_anchor(
    mut bounds: BoundingBox,
    footprint: &Polygon,
    obstacles: &[Polygon],
    target: Point,
    scale: Scale,
) -> Option<Point> {
    let tower = convex_hull(footprint.points.clone());
    let blocked = obstacles
        .iter()
        .map(|o| convex_hull(o.points.iter().flat_map(|&x| tower.points.iter().map(move |&y| x - y)).collect()))
        .collect::<Vec<_>>();
    bounds.offset(scale.scaled_epsilon());
    let mut best = None;
    let mut distance = f64::MAX;
    for region in diff_ex(&vec![bounds.polygon()], &blocked) {
        if region.contains(target, true) {
            return Some(target);
        }
        for edge in region.lines() {
            let (d, p) = edge.closest(target, false);
            if d < distance {
                distance = d;
                best = Some(p)
            }
        }
    }
    best
}

mod plan;
mod prime;
pub use plan::*;
pub use prime::*;

fn nozzle_change_width(nozzle: f32) -> f32 {
    match nozzle {
        0.2 => 0.5,
        0.4 => 1.,
        0.6 => 1.2,
        0.8 => 1.4,
        _ => 2. * nozzle * 1.25,
    }
}
