//! SLAPrintSteps.cpp, merge_slices_and_eval_stats. The serial ordering matches
//! the original running with one TBB worker. Multiple workers append times
//! in lock acquisition order, which can change even on identical input.
use orca_geometry::{ExPolygon, Scale, diff_ex, union_ex};

#[derive(Clone, Copy, Debug)]
pub struct Exposure {
    pub display_mm: [f64; 2],
    pub area_fill_percent: f64,
    pub fast_tilt: f64,
    pub slow_tilt: f64,
    pub initial: f64,
    pub normal: f64,
    pub faded_layers: u32,
}

/// Already positioned cross sections at a single print level.
pub struct Layer {
    pub height_mm: f32,
    pub models: Vec<ExPolygon>,
    pub supports: Vec<ExPolygon>,
}

#[derive(Debug, Default)]
pub struct Statistics {
    pub fast_layers: usize,
    pub slow_layers: usize,
    pub estimated_seconds: f64,
    pub object_mm3: f64,
    pub support_mm3: f64,
    pub layer_seconds: Vec<f64>,
}

impl Exposure {
    pub fn merge(self, layers: impl IntoIterator<Item = Layer>, scale: Scale) -> (Vec<Vec<ExPolygon>>, Statistics) {
        let mut stats = Statistics::default();
        let mut merged = Vec::new();
        let [w, h] = self.display_mm.map(|d| d / scale.factor());
        let threshold = w * h * (self.area_fill_percent * 0.01);
        let step = (self.initial - self.normal) / (f64::from(self.faded_layers) + 1.);
        let mut fade = self.initial;
        for (i, layer) in layers.into_iter().enumerate() {
            let mut models = union_ex(&layer.models);
            let supports = if layer.supports.is_empty() {
                vec![]
            } else if models.is_empty() {
                union_ex(&layer.supports)
            } else {
                diff_ex(&layer.supports, &models)
            };
            let model_area: f64 = models.iter().map(ExPolygon::area).sum();
            let support_area: f64 = supports.iter().map(ExPolygon::area).sum();
            stats.object_mm3 += model_area * f64::from(layer.height_mm);
            stats.support_mm3 += support_area * f64::from(layer.height_mm);
            models.extend(supports);
            merged.push(union_ex(&models));

            let tilt = if model_area + support_area <= threshold {
                stats.fast_layers += 1;
                self.fast_tilt
            } else {
                stats.slow_layers += 1;
                self.slow_tilt
            };
            let exposure = if i < 3 {
                self.initial
            } else if fade > self.normal {
                fade -= step;
                fade
            } else {
                self.normal
            };
            stats.layer_seconds.push(exposure + tilt);
            stats.estimated_seconds += exposure + tilt;
        }
        let unit = scale.factor() * scale.factor();
        stats.object_mm3 *= unit;
        stats.support_mm3 *= unit;
        if merged.is_empty() {
            stats.estimated_seconds = f64::NAN;
        }
        (merged, stats)
    }
}
