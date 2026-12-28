//! Fill/Fill.cpp, rotation templates. The template clock follows layer tops, including variable heights.
use super::{PrintObject, PrintSettings};
use std::f64::consts::PI;

fn number(input: &str) -> (f64, &str) {
    let mut end = 0;
    for (i, c) in input.char_indices() {
        if !matches!(c, '0'..='9' | '+' | '-' | '.' | 'e' | 'E') {
            break;
        }
        end = i + 1;
    }
    while end > 0 {
        if let Ok(n) = input[..end].parse() {
            return (n, &input[end..]);
        }
        end -= 1;
    }
    (0., input)
}

/// glibc srand(1), local to a single layer operation.
pub(super) struct RotationRandom {
    state: [i64; 31],
    index: usize,
}
impl RotationRandom {
    pub fn new() -> Self {
        let mut state = [1i64; 31];
        for i in 1..31 {
            state[i] = 16807 * state[i - 1] % 2147483647;
        }
        for i in 3..313 {
            state[i % 31] = (state[i % 31] + state[(i + 28) % 31]) & 0xffff_ffff;
        }
        Self { state, index: 3 }
    }
    fn draw(&mut self) -> f64 {
        let Self { state, index } = self;
        let n = (state[*index] + state[(*index + 28) % 31]) & 0xffff_ffff;
        state[*index] = n;
        *index = (*index + 1) % 31;
        (n >> 1) as f64 / 2147483647.
    }

    pub fn angle(&mut self, o: &PrintObject, p: &PrintSettings, id: usize, fixed: f64, template: &str) -> f64 {
        let radians = |v| PI * v / 180.;
        if template.is_empty() || o.layers.is_empty() {
            return radians(fixed);
        }
        let id = id.saturating_sub(o.layers[0].id);
        const FORMS: &str = "/NnZz$LlUuQq~^|#";
        if !template.contains(|c| FORMS.contains(c) || "+-%*@'\"cm".contains(c)) {
            let list: Vec<_> = template.split(',').filter_map(|v| v.trim().parse::<f64>().ok()).collect();
            return radians(if list.is_empty() { fixed } else { list[id % list.len()] });
        }
        let tokens: Vec<_> =
            template.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|s| !s.is_empty()).collect();
        let mut stopped = vec![false; tokens.len()];
        let mut t = 0;
        let mut repeats = 0;
        let mut base = 0.;
        let mut delta = 0.;
        let mut limit = o.layers[0].print_z - o.layers[0].height;
        let mut start = limit;
        let mut form = None;
        let mut neg = false;
        let mut result = 0.;
        for (i, l) in o.layers.iter().enumerate().take(id + 1) {
            let bottom = l.print_z - l.height;
            if limit < l.slice_z + o.slicing.object_print_z_min {
                if repeats > 0 {
                    limit += limit - start;
                    start = bottom;
                    repeats -= 1
                } else {
                    start = bottom;
                    limit = l.print_z;
                    form = None;
                    let mut noop = false;
                    loop {
                        if !stopped[t] {
                            let token = tokens[t];
                            stopped[t] = token.contains('!');
                            base += delta;
                            let absolute = token.as_bytes()[0].is_ascii_digit();
                            let (mut value, mut suffix) = number(token);
                            if let Some(rest) = suffix.strip_prefix('%') {
                                value *= 3.6;
                                suffix = rest
                            }
                            delta = value;
                            repeats = 1;
                            if let Some((_, count)) = token.split_once('*') {
                                let (n, rest) = number(count);
                                repeats = n as i32;
                                suffix = rest;
                            }
                            neg = false;
                            noop = repeats == 0;
                            if !noop {
                                let mut steps = match suffix.as_bytes().first() {
                                    Some(b'B') => p.default_region_config.bottom_shell_layers as f64,
                                    Some(b'T') => p.default_region_config.top_shell_layers as f64,
                                    _ => {
                                        form = suffix.chars().next().filter(|&c| FORMS.contains(c));
                                        if form.is_some() {
                                            suffix = &suffix[1..]
                                        }
                                        neg = suffix.starts_with('-');
                                        let (n, unit) = number(suffix);
                                        let n = n.abs();
                                        if n != 0. && !unit.is_empty() && !unit.starts_with('!') {
                                            limit = bottom
                                                + match unit.as_bytes()[0] {
                                                    b'%' => n * o.size[2] as f64 * 1e-8,
                                                    b'#' => n * o.config.layer_height,
                                                    b'\'' => n * 12. * 25.4,
                                                    b'"' => n * 25.4,
                                                    b'c' => n * 10.,
                                                    b'm' if unit.starts_with("mm") => n,
                                                    b'm' => n * 1000.,
                                                    _ => limit,
                                                };
                                            0.
                                        } else {
                                            n
                                        }
                                    }
                                };
                                if steps != 0. {
                                    if form.is_none() && !absolute {
                                        delta *= steps.trunc()
                                    }
                                    steps = (steps - 1.).max(0.);
                                    let index = (i as f64 + steps) as usize;
                                    limit = o.layers[index.min(o.layers.len() - 1)].print_z
                                        + index.saturating_sub(o.layers.len()) as f64 * o.config.layer_height;
                                }
                                repeats = (repeats - 1).max(0);
                            }
                            if absolute {
                                base = delta;
                                delta = 0.
                            }
                        }
                        t = (t + 1) % tokens.len();
                        if stopped.iter().all(|&v| v) || (!stopped[t] && (t == 0 || !noop)) {
                            break;
                        }
                    }
                }
            }
            let x = if neg { limit - l.print_z } else { l.print_z - start } / (limit - start);
            let wave = (x * PI * 2.).sin();
            let k = match form.unwrap_or('/') {
                'N' => x - wave / (PI * 2.),
                'n' => x - wave / (PI * 4.),
                'Z' => x + wave / (PI * 2.),
                'z' => x + wave / (PI * 4.),
                '$' => (x * 2. - 1.).asin() / PI + 0.5,
                'L' => (x * PI / 2.).sin(),
                'l' => 1. - (x * PI / 2.).cos(),
                'U' => 1. - (1. - x).powi(2),
                'u' => (1. - x).powi(2),
                'Q' => 1. - (1. - x).powf(3.),
                'q' => (1. - x).powf(3.),
                '~' => self.draw(),
                '^' => x + (self.draw() - 0.5),
                '|' => 0.5,
                '#' => {
                    if neg {
                        0.
                    } else {
                        1.
                    }
                }
                _ => x,
            };
            result = radians(base + delta * k);
        }
        result
    }
}
pub fn calculate_infill_rotation_angle(
    o: &PrintObject,
    p: &PrintSettings,
    id: usize,
    fixed: f64,
    template: &str,
) -> f64 {
    RotationRandom::new().angle(o, p, id, fixed, template)
}
