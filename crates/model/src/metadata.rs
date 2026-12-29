//! TextConfiguration.hpp, EmbossShape.hpp and Slicing.hpp.
use orca_config::DynamicConfig;
use orca_geometry::{ExPolygon, Scale, Transformation};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HorizontalAlign {
    Left,
    #[default]
    Center,
    Right,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VerticalAlign {
    Top,
    #[default]
    Center,
    Bottom,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontSource {
    #[default]
    Undefined,
    Windows,
    Linux,
    Mac,
    FilePath,
}

#[derive(Clone, Debug, Default)]
pub struct FontProperties {
    pub char_gap: Option<i32>,
    pub line_gap: Option<i32>,
    pub boldness: Option<f32>,
    pub skew: Option<f32>,
    pub collection_number: Option<u32>,
    pub per_glyph: bool,
    pub align: (HorizontalAlign, VerticalAlign),
    pub family: Option<String>,
    pub face_name: Option<String>,
    pub style: Option<String>,
    pub weight: Option<String>,
}
#[derive(Clone, Debug)]
pub struct TextConfiguration {
    pub text: String,
    pub name: String,
    pub path: String,
    pub source: FontSource,
    pub size_in_mm: f32,
    pub properties: FontProperties,
}
impl Default for TextConfiguration {
    fn default() -> Self {
        Self {
            text: "None".into(),
            name: String::new(),
            path: String::new(),
            source: FontSource::Undefined,
            size_in_mm: 10.,
            properties: Default::default(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SvgFile {
    pub path: String,
    pub path_in_3mf: String,
    pub file_data: Option<Arc<[u8]>>,
}

#[derive(Clone, Debug)]
pub struct EmbossShape {
    pub shapes_with_ids: Vec<(u32, Vec<ExPolygon>, bool)>,
    pub final_shape: Vec<ExPolygon>,
    pub is_healed: bool,
    pub scale: f64,
    pub depth: f64,
    pub use_surface: bool,
    pub fix_3mf_transform: Option<Transformation>,
    pub svg_file: Option<SvgFile>,
}
impl Default for EmbossShape {
    fn default() -> Self {
        Self {
            shapes_with_ids: vec![],
            final_shape: vec![],
            is_healed: false,
            scale: Scale::Standard.factor(),
            depth: 1.,
            use_surface: false,
            fix_3mf_transform: None,
            svg_file: None,
        }
    }
}

/// Preserve std::map's lexicographic ordering and replacement of equal keys.
#[derive(Clone, Debug, Default)]
pub struct LayerConfigRanges(Vec<([f64; 2], DynamicConfig)>);
impl LayerConfigRanges {
    pub fn insert(&mut self, range: [f64; 2], config: DynamicConfig) {
        match self.0.binary_search_by(|(key, _)| key.partial_cmp(&range).expect("ordered layer heights")) {
            Ok(i) => self.0[i].1 = config,
            Err(i) => self.0.insert(i, (range, config)),
        }
    }
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &([f64; 2], DynamicConfig)> {
        self.0.iter()
    }
    pub fn configs_mut(&mut self) -> impl Iterator<Item = &mut DynamicConfig> {
        self.0.iter_mut().map(|(_, config)| config)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl crate::BrimPoint {
    pub fn transform(&self, t: Transformation) -> orca_geometry::Vec3f {
        t.transform_point(self.pos.map(f64::from)).map(|x| x as f32)
    }
    pub fn set_transform(&mut self, t: Transformation) {
        self.pos = self.transform(t);
    }
}

#[derive(Clone, Debug)]
pub struct LayerHeightProfile {
    pub id: crate::ObjectId,
    data: Vec<f64>,
    timestamp: usize,
}
impl LayerHeightProfile {
    pub(crate) fn new(id: crate::ObjectId) -> Self {
        Self { id, data: Vec::new(), timestamp: 1 }
    }
    pub fn get(&self) -> &[f64] {
        &self.data
    }
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }
    pub fn timestamp_matches(&self, rhs: &Self) -> bool {
        self.timestamp == rhs.timestamp
    }
    fn touch(&mut self) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(2);
        self.timestamp = NEXT.fetch_add(1, Ordering::Relaxed);
    }
    pub fn set(&mut self, data: Vec<f64>) {
        if self.data != data {
            self.data = data;
            self.touch();
        }
    }
    pub fn clear(&mut self) {
        self.data.clear();
        self.touch();
    }
    pub fn assign(&mut self, rhs: &Self) {
        if !self.timestamp_matches(rhs) {
            self.data.clone_from(&rhs.data);
            self.timestamp = rhs.timestamp;
        }
    }
}

impl PartialEq for crate::BrimPoint {
    fn eq(&self, other: &Self) -> bool {
        self.pos == other.pos
            && (self.head_front_radius - other.head_front_radius).abs() < orca_geometry::EPSILON as f32
    }
}
