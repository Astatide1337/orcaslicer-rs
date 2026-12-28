//! Slicing.cpp: the heights of the layers of an object. A layer height profile is
//! a list of z and height pairs, based at the bottom of the object without a raft.
use crate::slicing_adaptive::SlicingAdaptive;
use orca_config::DynamicConfig;
use orca_config::option::get_at;
use orca_config::static_config::{PrintConfig, PrintObjectConfig};
use orca_geometry::{EPSILON, Vec3d};
use orca_model::{LayerConfigRanges, ModelObject};
use std::f64::consts::PI;

const MIN_LAYER_HEIGHT: f64 = 0.01;
const MIN_LAYER_HEIGHT_DEFAULT: f64 = 0.07;
/// How much the height may change from one adaptive layer to the next.
const LAYER_HEIGHT_CHANGE_STEP: f64 = 0.04;

pub(crate) fn lerp(a: f64, b: f64, t: f64) -> f64 {
    (1. - t) * a + t * b
}
pub(crate) fn is_approx(a: f64, b: f64) -> bool {
    (a - b).abs() < EPSILON
}

/// The least and greatest height of a variable layer, given the options of one nozzle.
fn height_limits(min: f64, max: f64, nozzle_diameter: f64) -> [f64; 2] {
    let min = if min == 0. { MIN_LAYER_HEIGHT_DEFAULT } else { min.max(MIN_LAYER_HEIGHT) };
    [min, min.max(if max == 0. { 0.75 * nozzle_diameter } else { max })]
}
/// Filaments count from 1; 0 means the first one.
fn height_limits_from_nozzle(config: &PrintConfig, filament: i32) -> [f64; 2] {
    let at = |v: &[f64]| *get_at(v, filament.wrapping_sub(1) as usize);
    height_limits(at(&config.min_layer_height), at(&config.max_layer_height), at(&config.nozzle_diameter))
}
/// The same for the presets that are being edited. `None` when an option is missing.
pub fn layer_height_limits(config: &DynamicConfig, filament: i32) -> Option<[f64; 2]> {
    let at = |key| config.floats(key).filter(|v| !v.is_empty()).map(|v| *get_at(v, filament.wrapping_sub(1) as usize));
    Some(height_limits(at("min_layer_height")?, at("max_layer_height")?, at("nozzle_diameter")?))
}

/// The layers of an object, with or without a raft under it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlicingParameters {
    pub valid: bool,
    pub base_raft_layers: usize,
    /// Including the contact layer.
    pub interface_raft_layers: usize,
    pub base_raft_layer_height: f64,
    pub interface_raft_layer_height: f64,
    pub contact_raft_layer_height: f64,
    /// Used where neither a height range nor a profile says otherwise.
    pub layer_height: f64,
    pub min_layer_height: f64,
    pub max_layer_height: f64,
    pub max_support_layer_height: f64,
    /// The first layer on the bed, of the raft or of the object.
    pub first_print_layer_height: f64,
    pub first_object_layer_height: f64,
    /// Printed over a raft that does not dissolve.
    pub first_object_layer_bridging: bool,
    pub zero_gap_interface_top: bool,
    pub zero_gap_interface_bottom: bool,
    pub zero_gap_interface_raft: bool,
    pub gap_raft_object: f64,
    pub gap_object_support: f64,
    pub gap_support_object: f64,
    pub raft_base_top_z: f64,
    pub raft_interface_top_z: f64,
    pub raft_contact_top_z: f64,
    /// The height of the raft and the gap above it.
    pub object_print_z_min: f64,
    /// Scaled to compensate for shrinkage.
    pub object_print_z_max: f64,
    pub object_print_z_uncompensated_max: f64,
    pub object_shrinkage_compensation_z: f64,
    /// The bed of a belt printer in slicing coordinates.
    pub belt_floor_shear_factor: f64,
    pub belt_floor_from_axis: BeltAxis,
    pub belt_floor_z_shift: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BeltAxis {
    X,
    #[default]
    Y,
}

impl SlicingParameters {
    /// `extruders` are the filaments of the object, counted from 0.
    pub fn from_config(
        print: &PrintConfig,
        object: &PrintObjectConfig,
        object_height: f64,
        extruders: &[u32],
        shrinkage_compensation: Vec3d,
    ) -> Self {
        let layer_height = object.layer_height;
        let first =
            if print.initial_layer_print_height <= 0. { layer_height } else { print.initial_layer_print_height };
        let diameter = |filament: i32| *get_at(&print.nozzle_diameter, filament.wrapping_sub(1) as usize);

        let top_gap = object.support_top_z_distance;
        let zero_top = top_gap == 0.;
        let top_layers = object.support_interface_top_layers;
        let bottom_layers = object.support_interface_bottom_layers;
        // A negative number of bottom layers means as many as on the top.
        let bottom_layers = if bottom_layers < 0 { top_layers } else { bottom_layers };
        let zero_gap_interface_top = top_layers > 0 && zero_top;
        let zero_gap_interface_bottom = bottom_layers > 0 && (object.support_bottom_z_distance == 0. || zero_top);
        let zero_gap_interface_raft = object.raft_contact_distance == 0. || zero_top;
        let gap = |zero: bool, distance: f64| {
            if zero {
                0.
            } else if print.independent_support_layer_height {
                distance
            } else {
                (distance / layer_height + EPSILON).round() * layer_height
            }
        };

        let mut p = Self {
            valid: true,
            layer_height,
            first_print_layer_height: first,
            first_object_layer_height: first,
            object_print_z_max: object_height * shrinkage_compensation[2],
            object_print_z_uncompensated_max: object_height,
            object_shrinkage_compensation_z: shrinkage_compensation[2],
            base_raft_layers: object.raft_layers as usize,
            zero_gap_interface_top,
            zero_gap_interface_bottom,
            zero_gap_interface_raft,
            gap_raft_object: gap(zero_gap_interface_raft, object.raft_contact_distance),
            gap_object_support: gap(zero_gap_interface_bottom, object.support_bottom_z_distance),
            gap_support_object: gap(zero_gap_interface_top, top_gap),
            min_layer_height: MIN_LAYER_HEIGHT,
            max_layer_height: f64::MAX,
            ..Self::default()
        };

        let mut limit = |filament| {
            let [min, max] = height_limits_from_nozzle(print, filament);
            p.min_layer_height = p.min_layer_height.max(min);
            p.max_layer_height = p.max_layer_height.min(max);
            p.max_layer_height
        };
        if object.enable_support || object.raft_layers > 0 || object.enforce_support_layers > 0 {
            limit(object.support_filament);
            p.max_support_layer_height = limit(object.support_interface_filament);
        }
        if extruders.is_empty() {
            limit(0);
        }
        for &extruder in extruders {
            limit(extruder as i32 + 1);
        }
        p.min_layer_height = p.min_layer_height.min(layer_height);
        p.max_layer_height = p.max_layer_height.max(layer_height);

        if p.base_raft_layers > 0 {
            p.interface_raft_layers = p.base_raft_layers.div_ceil(2);
            p.base_raft_layers -= p.interface_raft_layers;
            // Inner raft layers are as high as the nozzle allows.
            let interface = layer_height.max(0.75 * diameter(object.support_interface_filament));
            p.base_raft_layer_height = layer_height.max(0.75 * diameter(object.support_filament));
            p.interface_raft_layer_height = interface;
            p.contact_raft_layer_height = interface;
            p.first_object_layer_height = layer_height;
            if p.raft_layers() == 1 {
                p.contact_raft_layer_height = first;
                p.raft_contact_top_z = first;
            } else {
                // The first layer and the contact layer have heights of their own.
                p.raft_base_top_z = first + (p.base_raft_layers - 1) as f64 * p.base_raft_layer_height;
                p.raft_interface_top_z =
                    p.raft_base_top_z + (p.interface_raft_layers - 1) as f64 * p.interface_raft_layer_height;
                p.raft_contact_top_z = p.raft_interface_top_z + p.contact_raft_layer_height;
            }
            let print_z = p.raft_contact_top_z + p.gap_raft_object;
            p.object_print_z_min = print_z;
            p.object_print_z_max += print_z;
            p.object_print_z_uncompensated_max += print_z;
        }
        p
    }

    pub fn raft_layers(&self) -> usize {
        self.base_raft_layers + self.interface_raft_layers
    }
    pub fn has_raft(&self) -> bool {
        self.raft_layers() > 0
    }
    pub fn first_object_layer_height_fixed(&self) -> bool {
        !self.has_raft() || self.first_object_layer_bridging
    }
    /// The height of the object without the raft.
    pub fn object_height(&self) -> f64 {
        self.object_print_z_max - self.object_print_z_min
    }
    pub fn object_uncompensated_height(&self) -> f64 {
        self.object_print_z_uncompensated_max - self.object_print_z_min
    }

    /// Both objects have the same layers, unless their height varies.
    pub fn equal_layering(&self, other: &Self) -> bool {
        let layers = |p: &Self| {
            (
                [p.base_raft_layers, p.interface_raft_layers],
                [p.base_raft_layer_height, p.interface_raft_layer_height, p.contact_raft_layer_height],
                [p.layer_height, p.first_print_layer_height, p.first_object_layer_height],
                p.first_object_layer_bridging,
                [p.raft_base_top_z, p.raft_interface_top_z, p.raft_contact_top_z, p.object_print_z_min],
            )
        };
        layers(self) == layers(other)
    }
}

/// The profile that the height ranges of an object describe.
pub fn layer_height_profile_from_ranges(params: &SlicingParameters, ranges: &LayerConfigRanges) -> Vec<f64> {
    let top = params.object_uncompensated_height();
    // Where ranges overlap, the lower one wins.
    let mut separate: Vec<([f64; 2], f64)> = Vec::with_capacity(ranges.iter().len() + 1);
    let first = params.first_object_layer_height;
    if params.first_object_layer_height_fixed() {
        separate.push(([0., first], first));
    }
    for ([lo, hi], config) in ranges.iter() {
        let hi = hi.min(top);
        let lo = separate.last().map_or(*lo, |last| lo.max(last.0[1]));
        if lo + EPSILON < hi {
            separate.push(([lo, hi], range_layer_height(config)));
        }
    }

    let mut profile: Vec<f64> = vec![];
    let last_z = |profile: &[f64]| if profile.is_empty() { 0. } else { profile[profile.len() - 2] };
    let append = |profile: &mut Vec<f64>, z: f64, height: f64| {
        let n = profile.len();
        if n > 0 && is_approx(profile[n - 1], height) {
            if is_approx(profile[n - 2], z) {
                return;
            }
            if n >= 4 && is_approx(profile[n - 3], height) {
                // The third point of the same height in a row moves the second one.
                profile[n - 2] = z;
                return;
            }
        }
        profile.extend([z, height]);
    };
    for ([lo, hi], height) in separate {
        let z = last_z(&profile);
        if lo > z + EPSILON {
            append(&mut profile, z, params.layer_height);
            append(&mut profile, lo, params.layer_height);
        }
        append(&mut profile, lo, height);
        append(&mut profile, hi, height);
    }
    let z = last_z(&profile);
    if z < top {
        append(&mut profile, z, params.layer_height);
        append(&mut profile, top, params.layer_height);
    }
    profile
}

fn range_layer_height(config: &DynamicConfig) -> f64 {
    config.float("layer_height").expect("a height range has a layer height")
}

/// A profile that keeps the steps on sloped surfaces small. `quality` goes from
/// 0, the thinnest layers, to 1.
pub fn layer_height_profile_adaptive(params: &SlicingParameters, object: &ModelObject, quality: f32) -> Vec<f64> {
    let mut adaptive = SlicingAdaptive::new(params, object);
    let first = params.first_object_layer_height;
    let top = params.object_uncompensated_height();
    let mut profile = vec![0., first];
    if params.first_object_layer_height_fixed() {
        profile.extend([first, first]);
    }
    let mut last = first;
    let mut print_z = first;
    while print_z + EPSILON < top {
        let mut height = adaptive.next_layer_height(print_z as f32, quality).min(params.max_layer_height as f32);
        if last < height.into() && f64::from(height) - last > LAYER_HEIGHT_CHANGE_STEP {
            height = (last + LAYER_HEIGHT_CHANGE_STEP) as f32
        } else if last > height.into() && last - f64::from(height) > LAYER_HEIGHT_CHANGE_STEP {
            height = (last - LAYER_HEIGHT_CHANGE_STEP) as f32
        }
        if let Some((_, config)) = object.layer_config_ranges.iter().find(|(r, _)| print_z >= r[0] && print_z <= r[1]) {
            height = range_layer_height(config) as f32
        }
        last = height.into();
        profile.extend([print_z, last]);
        print_z += last;
    }
    let gap = top - profile[profile.len() - 2];
    if gap > 0. {
        profile.extend([top, gap.clamp(params.min_layer_height, params.max_layer_height)]);
    }
    profile
}

#[derive(Clone, Copy, Debug)]
pub struct Smoothing {
    pub radius: u32,
    /// Never raise a layer height.
    pub keep_min: bool,
}
impl Default for Smoothing {
    fn default() -> Self {
        Self { radius: 5, keep_min: false }
    }
}

/// Blurs a profile, with a bias to the minimum layer height.
pub fn smooth_height_profile(profile: &[f64], params: &SlicingParameters, smoothing: Smoothing) -> Vec<f64> {
    let mut profile = profile.to_vec();
    // The first layer keeps its height.
    let skip = if params.first_object_layer_height_fixed() { 4 } else { 0 };
    if profile.len() < skip + 6 {
        return profile;
    }
    let radius = smoothing.radius.max(1);
    let sigma = 0.3 * f64::from(radius - 1) + 0.8;
    let two_sq_sigma = 2. * sigma * sigma;
    let scale = 1. / (PI * two_sq_sigma).sqrt();
    let kernel: Vec<f64> = (0..=2 * radius)
        .map(|i| {
            let x = f64::from(i) - f64::from(radius);
            scale * (-x * x / two_sq_sigma).exp()
        })
        .collect();
    let radius = radius as usize;
    let [min, max] = [params.min_layer_height, params.max_layer_height];
    let inv_delta = if max - min != 0. { 1. / (max - min) } else { 1. };
    let max_dz_band = radius as f64 * params.layer_height;

    for _ in 0..6 {
        let source = profile.clone();
        for i in (skip..source.len()).step_by(2) {
            let (z, h) = (source[i], source[i + 1]);
            let begin = i.saturating_sub(2 * radius).max(skip);
            let end = (i + 2 * radius).min(source.len() - 2);
            let (mut height, mut total) = (0., 0.);
            for j in (begin..=end).step_by(2) {
                if (z - source[j]).abs() * params.layer_height <= max_dz_band {
                    let bias = ((max - source[j + 1]).abs() * inv_delta).sqrt();
                    let weight = kernel[radius + j / 2 - i / 2] * bias;
                    height += weight * source[j + 1];
                    total += weight;
                }
            }
            height = (if total == 0. { h } else { height / total }).clamp(min, max);
            profile[i + 1] = if smoothing.keep_min { height.min(h) } else { height };
        }
    }
    profile
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerHeightEdit {
    Increase,
    Decrease,
    /// Towards the regular layer height.
    Reduce,
    Smooth,
}

/// Changes the profile around `z` by at most `delta`, fading out over `band_width`.
pub fn adjust_layer_height_profile(
    object: &ModelObject,
    params: &SlicingParameters,
    profile: &mut Vec<f64>,
    z: f64,
    mut delta: f64,
    band_width: f64,
    action: LayerHeightEdit,
) {
    use LayerHeightEdit::*;
    let bottom = if params.first_object_layer_height_fixed() { params.first_object_layer_height } else { 0. };
    let top = params.object_uncompensated_height();
    if z < bottom || z > top {
        return;
    }
    let [min, max] = [params.min_layer_height, params.max_layer_height];
    // The height at `at` between the point at `i` and the next one.
    let height_at = |profile: &[f64], i: usize, at: f64| match profile[i..] {
        [z1, h1, z2, h2, ..] => lerp(h1, h2, (at - z1) / (z2 - z1)),
        _ => profile[i + 1],
    };
    let n = profile.len();
    let i = (0..n).step_by(2).find(|&i| i + 2 == n || profile[i + 2] > z);
    let current = i.map_or(params.layer_height, |i| height_at(profile, i, z));
    if object.layer_config_ranges.iter().any(|(r, _)| z >= r[0] - current && z <= r[1] + current) {
        return;
    }

    match action {
        Increase | Decrease => {
            if action == Decrease {
                delta = -delta
            }
            if delta > 0. {
                if current >= max - EPSILON {
                    return;
                }
                delta = delta.min(max - current)
            } else {
                if current <= min + EPSILON {
                    return;
                }
                delta = delta.max(min - current)
            }
        }
        Reduce | Smooth => {
            delta = delta.abs().min((params.layer_height - current).abs());
            if delta < EPSILON {
                return;
            }
        }
    }

    let weight = |at: f64, amplitude: f64| {
        let d = at - z;
        if d.abs() < 0.5 * band_width { amplitude + amplitude * (2. * PI * d / band_width).cos() } else { 0. }
    };
    // Resample the profile inside the band. Its upper end is not limited to the
    // top, so that the last point can be changed as well.
    let lo = bottom.max(z - 0.5 * band_width);
    let hi = z + 0.5 * band_width;
    // The last point below `at`. Upstream reads in front of the profile when
    // even the first point is not below.
    let below = |profile: &[f64], from: usize, at: f64| {
        let next = (from..n).step_by(2).find(|&i| profile[i] >= at).unwrap_or(n);
        next.saturating_sub(2)
    };
    let mut i = below(profile, 0, lo);
    let mut changed = if profile[i] < lo { profile[..i + 2].to_vec() } else { vec![] };
    let mut resampled = changed.len()..0;
    let mut at = lo;
    while at < hi {
        let mut height = height_at(profile, i, at);
        match action {
            Increase | Decrease => height += weight(at, 0.5) * delta,
            Reduce => {
                let excess = height - params.layer_height;
                let step = weight(at, 0.5) * delta;
                height += if excess.abs() <= step {
                    -excess
                } else if excess > 0. {
                    -step
                } else {
                    step
                }
            }
            Smooth => {}
        }
        height = height.clamp(min, max);
        let last_z = changed.len().checked_sub(2).map(|i| changed[i]);
        if at == top {
            if last_z.is_some_and(|z| z + EPSILON > at) {
                changed.truncate(changed.len() - 2);
            }
            changed.extend([at, height]);
            i = n;
            break;
        }
        if last_z.is_none_or(|z| z + EPSILON < at) {
            changed.extend([at, height]);
        }
        at = (at + 0.1).min(top);
        i = below(profile, i + 2, at);
    }
    i += 2;
    resampled.end = changed.len();
    if i < n {
        changed.extend(&profile[i..]);
    } else if changed[changed.len() - 2] + 0.5 * EPSILON < top {
        changed.extend(&profile[n - 2..]);
    }
    *profile = changed;

    if action == Smooth {
        if resampled.end == profile.len() {
            resampled.end -= 2
        }
        for _ in 0..6 {
            let source = profile.clone();
            for i in resampled.clone().step_by(2) {
                let t = weight(source[i], 0.25);
                let (h, next) = (source[i + 1], source[i + 3]);
                profile[i + 1] = match i.checked_sub(1) {
                    None => (1. - t) * h + t * next,
                    Some(before) => (1. - t) * h + 0.5 * t * (source[before] + next),
                }
            }
        }
    }
}

/// The bottom and top of every layer of the object, without the raft.
pub fn generate_object_layers(params: &SlicingParameters, profile: &[f64], precise_z_height: bool) -> Vec<f64> {
    let mut layers = vec![];
    let mut print_z = 0.;
    if params.first_object_layer_height_fixed() {
        print_z = params.first_object_layer_height;
        layers.extend([0., print_z]);
    }
    let compensation = params.object_shrinkage_compensation_z;
    let top = params.object_height();
    let mut i = 0;
    let mut slice_z = print_z + 0.5 * params.min_layer_height;
    while slice_z < top {
        let mut height = params.min_layer_height;
        if !profile.is_empty() {
            while profile.get(i + 2).is_some_and(|z| slice_z >= z * compensation) {
                i += 2
            }
            height = profile[i + 1];
            if let [z1, h1, z2, h2, ..] = profile[i..] {
                let (z1, z2) = (z1 * compensation, z2 * compensation);
                height = lerp(h1, h2, (slice_z - z1) / (z2 - z1));
            }
        }
        if print_z + 0.5 * height >= top {
            break;
        }
        layers.push(print_z);
        print_z += height;
        layers.push(print_z);
        slice_z = print_z + 0.5 * params.min_layer_height;
    }
    if precise_z_height {
        align_to_object_height(params, &mut layers);
    }
    layers
}

/// Changes the last five layers so that they end at the top of the object.
fn align_to_object_height(params: &SlicingParameters, layers: &mut [f64]) {
    let n = layers.len();
    let height = params.object_height();
    // Five layers besides the first one.
    if n < 12 || is_approx(layers[n - 1], height) {
        return;
    }
    let tail = &mut layers[n - 10..];
    let mut heights: [f64; 5] = std::array::from_fn(|i| tail[2 * i + 1] - tail[2 * i]);
    let grow = tail[9] < height;
    let mut gap = (tail[9] - height).abs();
    let mut adjustable = [true; 5];
    while gap > 0. {
        let count = adjustable.iter().filter(|&&a| a).count();
        if count == 0 {
            return;
        }
        let step = gap / count as f64;
        gap = 0.;
        // Layers at their limit still take a step in later rounds, as they do upstream.
        for (h, adjustable) in heights.iter_mut().zip(&mut adjustable) {
            if grow {
                let max = params.max_layer_height;
                if *adjustable && is_approx(*h, max) {
                    gap += step;
                    *adjustable = false
                } else if *adjustable && *h + step > max {
                    gap += *h + step - max;
                    *h = max;
                    *adjustable = false
                } else {
                    *h += step
                }
            } else {
                let min = params.min_layer_height;
                if *adjustable && is_approx(*h, min) {
                    gap += step;
                    *adjustable = false
                } else if *adjustable && *h - step < min {
                    gap += min + step - *h;
                    *h = min;
                    *adjustable = false
                } else {
                    *h -= step
                }
            }
        }
        if is_approx(gap, 0.) {
            break;
        }
    }
    for (i, h) in heights.into_iter().enumerate() {
        if i > 0 {
            tail[2 * i] = tail[2 * i - 1]
        }
        tail[2 * i + 1] = tail[2 * i] + h
    }
}

/// Whether all layers but the first have the regular height.
pub fn check_object_layers_fixed(params: &SlicingParameters, profile: &[f64]) -> bool {
    let n = profile.len();
    if n != 4 && n != 8 {
        return false;
    }
    let first = params.first_object_layer_height;
    if !is_approx(profile[1], profile[3])
        || n == 8 && !(profile[2] == profile[4] && is_approx(profile[5], profile[7]))
        || profile[2] < 0.5 * first + EPSILON
        || !is_approx(profile[3], first)
    {
        return false;
    }
    let second = first + 0.5 * params.layer_height;
    second > profile[n - 2] || second >= profile[n - 4] + EPSILON && is_approx(profile[n - 1], params.layer_height)
}

/// Paints the layers as RGBA rows for the layer height editor, from green for thin
/// to red for thick layers. The last pixel of a row repeats the first one of the
/// next. With `half_size` the same at half the size follows in `data`.
/// Returns the number of cells used at the full size.
pub fn layer_height_texture(
    params: &SlicingParameters,
    layers: &[f64],
    data: &mut [u8],
    rows: usize,
    cols: usize,
    half_size: bool,
) -> usize {
    const PALETTE: [[f64; 3]; 8] = [
        [0x1A as f64, 0x98 as f64, 0x50 as f64],
        [0x66 as f64, 0xBD as f64, 0x63 as f64],
        [0xA6 as f64, 0xD9 as f64, 0x6A as f64],
        [0xD9 as f64, 0xF1 as f64, 0xEB as f64],
        [0xFE as f64, 0xE6 as f64, 0xEB as f64],
        [0xFD as f64, 0xAE as f64, 0x61 as f64],
        [0xF4 as f64, 0x6D as f64, 0x43 as f64],
        [0xD7 as f64, 0x30 as f64, 0x27 as f64],
    ];
    let height = params.object_height();
    let cells = ((cols - 1) * rows).min((16. * (height / params.min_layer_height)).ceil() as usize);
    let mut spread =
        2. * (params.max_layer_height - params.layer_height).max(params.layer_height - params.min_layer_height);
    if spread == 0. {
        spread = params.layer_height
    }
    let (full, half) = data.split_at_mut(rows * cols * 4);
    let cell_to_z = height / (cells as f64 - 1.);
    let paint = |data: &mut [u8], cells: usize, cols: usize, shaded: bool| {
        let last = cells as i32 - 1;
        let z_to_cell = f64::from(last) / height;
        for layer in layers.chunks_exact(2) {
            let [lo, hi] = [layer[0], layer[1]];
            let mid = 0.5 * (lo + hi);
            let h = hi - lo;
            let at = (0.5 * spread + (h - params.layer_height)) * (PALETTE.len() - 1) as f64 / spread;
            let i = (at.floor() as i32).clamp(0, PALETTE.len() as i32 - 1) as usize;
            let t = at - i as f64;
            let next = PALETTE[(i + 1).min(PALETTE.len() - 1)];
            let color: [f64; 3] = std::array::from_fn(|c| lerp(PALETTE[i][c], next[c], t));
            let from = ((lo * z_to_cell).ceil() as i32).clamp(0, last);
            let to = ((hi.min(height) * z_to_cell).floor() as i32).clamp(0, last);
            for cell in from..=to {
                let shade = if shaded { (PI * 0.7 * (mid - cell_to_z * f64::from(cell)) / h).cos() } else { 1. };
                let cell = cell as usize;
                let (row, col) = (cell / (cols - 1), cell % (cols - 1));
                let at = (row * cols + col) * 4;
                let [r, g, b] = color.map(|c| (shade * c + 0.5).floor().clamp(0., 255.) as u8);
                // Upstream writes past the end of a half-size texture whose full size is well filled.
                if col == 0 && row > 0 && at <= data.len() {
                    data[at - 4..at].copy_from_slice(&[r, g, b, 255]);
                }
                if let Some(pixel) = data.get_mut(at..at + 4) {
                    pixel.copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
    };
    paint(full, cells, cols, true);
    if half_size {
        paint(half, cells / 2, cols / 2, false);
    }
    cells
}
