//! libvgcode ColorRange.cpp, Types.cpp and ViewerImpl.cpp.
use super::*;
pub type Rgb = [u8; 3];
pub type Rgba = [u8; 4];
pub(crate) const DUMMY: Rgba = [64, 64, 64, 255];
pub const ROLE_COLORS: [Rgb; 20] = [
    [230, 179, 179],
    [255, 230, 77],
    [255, 125, 56],
    [31, 31, 255],
    [176, 48, 41],
    [150, 84, 204],
    [240, 64, 64],
    [255, 140, 105],
    [77, 128, 186],
    [255, 255, 255],
    [0, 135, 110],
    [0, 255, 0],
    [0, 128, 0],
    [179, 227, 171],
    [94, 209, 148],
    [102, 92, 199],
    [77, 128, 186],
    [0, 59, 110],
    [0, 64, 0],
    [128, 128, 128],
];
pub const OPTION_COLORS: [Rgb; 9] = [
    [56, 72, 155],
    [255, 255, 0],
    [205, 34, 214],
    [73, 173, 207],
    [230, 230, 230],
    [193, 190, 99],
    [218, 148, 139],
    [82, 240, 131],
    [226, 210, 67],
];
pub const PALETTE: [Rgb; 11] = [
    [11, 44, 122],
    [19, 89, 133],
    [28, 136, 145],
    [4, 214, 15],
    [170, 242, 0],
    [252, 249, 3],
    [245, 206, 10],
    [227, 136, 32],
    [209, 104, 48],
    [194, 82, 60],
    [148, 38, 22],
];
pub fn filament(hex: &str) -> Rgba {
    let Some(s) = hex.strip_prefix('#') else { return DUMMY };
    if !matches!(s.len(), 6 | 8) || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return DUMMY;
    }
    let mut c = [255; 4];
    for (i, x) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        c[i] = u8::from_str_radix(std::str::from_utf8(x).unwrap(), 16).unwrap();
    }
    let a = (c[3] as f32 / 255.).max(0.1);
    if c[..3].iter().all(|x| *x < 51) {
        c[..3].fill(((0.2 + 0.3 * (1. - a)) * 255.) as u8);
    }
    for x in &mut c[..3] {
        *x = (*x).max(48);
    }
    c[3] = (a * 255.).round() as u8;
    c
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Summary,
    FeatureType,
    ColorPrint,
    Speed,
    ActualSpeed,
    Height,
    Width,
    VolumetricFlowRate,
    ActualVolumetricFlowRate,
    LayerTimeLinear,
    LayerTimeLogarithmic,
    FanSpeed,
    Temperature,
    PressureAdvance,
    Acceleration,
    Jerk,
    Tool,
}
use View::*;
pub const VIEWS: [View; 17] = [
    Summary,
    FeatureType,
    ColorPrint,
    Speed,
    ActualSpeed,
    Height,
    Width,
    VolumetricFlowRate,
    ActualVolumetricFlowRate,
    LayerTimeLinear,
    LayerTimeLogarithmic,
    FanSpeed,
    Temperature,
    PressureAdvance,
    Acceleration,
    Jerk,
    Tool,
];
impl View {
    fn motion(self) -> bool {
        matches!(self, Speed | ActualSpeed | Acceleration | Jerk)
    }
    fn value(self, v: &Vertex) -> f32 {
        match self {
            Speed => v.feedrate,
            ActualSpeed => v.actual_feedrate,
            Height => v.height,
            Width => v.width,
            VolumetricFlowRate => v.feedrate * v.mm3_per_mm,
            ActualVolumetricFlowRate => v.actual_feedrate * v.mm3_per_mm,
            FanSpeed => v.fan_speed,
            Temperature => v.temperature,
            PressureAdvance => v.pressure_advance,
            Acceleration => v.acceleration,
            Jerk => v.jerk,
            _ => v.layer_duration,
        }
    }
}
#[derive(Clone, Debug)]
pub struct ColorRange {
    pub bounds: [f32; 2],
    count: usize,
    log: bool,
}
impl Default for ColorRange {
    fn default() -> Self {
        Self { bounds: [f32::MAX, -f32::MAX], count: 0, log: false }
    }
}
impl ColorRange {
    fn update(&mut self, x: f32) {
        if !self.bounds.contains(&x) {
            self.count += 1;
        }
        self.bounds[0] = self.bounds[0].min(x);
        self.bounds[1] = self.bounds[1].max(x);
    }
    fn step(&self) -> f32 {
        let [a, b] = self.bounds;
        if !self.log {
            (b - a) / 10.
        } else if a == 0. {
            0.
        } else {
            (b / a).ln() / 10.
        }
    }
    pub fn legend(&self) -> Vec<(f32, Rgb)> {
        let [a, b] = self.bounds;
        match self.count {
            0 => vec![],
            1 => vec![(a, self.at(a))],
            2 => vec![(a, PALETTE[0]), (b, PALETTE[10])],
            _ => PALETTE
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let d = i as f32 * self.step();
                    (if self.log { ((a as f64).ln() + d as f64).exp() as f32 } else { a + d }, *c)
                })
                .collect(),
        }
    }
    pub fn at(&self, x: f32) -> Rgb {
        if self.count == 0 {
            return PALETTE[0];
        }
        let [a, b] = self.bounds;
        let x = x.clamp(a, b);
        let step = self.step();
        let t = if step > 0. { if self.log { (x / a).ln() / step } else { (x - a) / step } } else { 0. };
        let i = (t as usize).min(10);
        let j = (i + 1).min(10);
        let t = (t - i as f32).clamp(0., 1.);
        std::array::from_fn(|k| ((1. - t) * PALETTE[i][k] as f32 + t * PALETTE[j][k] as f32) as u8)
    }
}
fn bin(x: f32) -> f32 {
    let i = [0.095, 0.0095, 0.00095, 0.000095].partition_point(|&a| x < a);
    let scaled = x * [100., 1000., 10000., 100000., 1000000.][i];
    (f64::from(scaled) + 0.5).floor() as f32 * [0.01, 0.001, 0.0001, 0.00001, 0.000001][i]
}
impl Preview {
    pub fn color_range(&self, s: &Settings) -> ColorRange {
        let mut r = ColorRange { log: s.view == LayerTimeLogarithmic, ..Default::default() };
        match s.view {
            Summary | ColorPrint | FeatureType | Tool => {}
            LayerTimeLinear | LayerTimeLogarithmic => {
                for l in &self.layers {
                    r.update(l.time[s.stealth as usize]);
                }
            }
            view => {
                for v in &self.vertices {
                    let x = view.value(v);
                    if view.motion() {
                        if v.kind == Kind::Extrude || matches!(v.kind, Kind::Travel | Kind::Wipe) && s.visible(v) {
                            r.update(x);
                        }
                    } else if v.kind == Kind::Extrude {
                        if view == PressureAdvance {
                            if x >= 0. {
                                r.update(x);
                            }
                        } else if !matches!(view, Width | VolumetricFlowRate | ActualVolumetricFlowRate)
                            || v.role != Role::Custom
                            || s.visible(v)
                        {
                            r.update(bin(x));
                        }
                    }
                }
            }
        }
        r
    }
    pub fn color(&self, s: &Settings, r: &ColorRange, v: &Vertex) -> Rgba {
        let opaque = |[a, b, c]: Rgb| [a, b, c, 255];
        if v.kind == Kind::Noop {
            return DUMMY;
        }
        if let Some(i) = option(v.kind)
            && (i >= 2 || !s.view.motion() && (i == 1 || !matches!(s.view, Tool | Summary | ColorPrint)))
        {
            return opaque(OPTION_COLORS[i]);
        }
        let l = &self.layers[v.layer_id as usize];
        let mut c = match s.view {
            FeatureType => opaque(ROLE_COLORS[role_id(v.role)]),
            Tool => self.tools.get(v.tool as usize).copied().unwrap_or(DUMMY),
            Summary | ColorPrint => {
                if l.unknown_colors > 0 || self.colors.is_empty() {
                    DUMMY
                } else {
                    self.colors[v.color as usize % self.colors.len()]
                }
            }
            LayerTimeLinear | LayerTimeLogarithmic => opaque(r.at(l.time[s.stealth as usize])),
            view => opaque(r.at(view.value(v))),
        };
        if !s.translucent || v.kind != Kind::Extrude {
            c[3] = 255;
        }
        c
    }
}
