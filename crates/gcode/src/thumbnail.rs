//! GCode/ThumbnailData.cpp
use serde::{Deserialize, Serialize};
#[derive(Default, Clone)]
pub struct ThumbnailData {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}
impl ThumbnailData {
    pub fn set(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width, height) == (self.width, self.height) {
            return;
        }
        self.width = width;
        self.height = height;
        self.pixels = vec![255; width.wrapping_mul(height).wrapping_mul(4) as usize];
    }
    pub fn reset(&mut self) {
        self.width = 0;
        self.height = 0;
        self.pixels.clear();
    }
    pub fn is_valid(&self) -> bool {
        self.width != 0
            && self.height != 0
            && self.pixels.len() as u32 == self.width.wrapping_mul(self.height).wrapping_mul(4)
    }
    pub fn load_from(&mut self, other: &Self) {
        self.set(other.width, other.height);
        self.pixels.clone_from(&other.pixels);
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct BBoxData {
    #[serde(serialize_with = "as_double")]
    pub area: f32,
    pub bbox: Vec<f64>,
    pub id: i32,
    #[serde(serialize_with = "as_double")]
    pub layer_height: f32,
    pub name: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct PlateBBoxData {
    pub bbox_all: Vec<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bbox_objects: Vec<BBoxData>,
    pub bed_type: String,
    pub filament_colors: Vec<String>,
    pub filament_ids: Vec<i32>,
    pub first_extruder: i32,
    #[serde(skip_deserializing)]
    #[serde(serialize_with = "as_double")]
    pub first_layer_time: f32,
    pub is_seq_print: bool,
    #[serde(serialize_with = "as_double")]
    pub nozzle_diameter: f32,
    pub version: i32,
}
impl Default for PlateBBoxData {
    fn default() -> Self {
        Self {
            bbox_all: vec![],
            bbox_objects: vec![],
            bed_type: String::new(),
            filament_colors: vec![],
            filament_ids: vec![],
            first_extruder: 0,
            first_layer_time: 0.,
            is_seq_print: false,
            nozzle_diameter: 0.4,
            version: 2,
        }
    }
}
impl PlateBBoxData {
    pub fn is_valid(&self) -> bool {
        !self.bbox_objects.is_empty()
    }
    pub fn from_json(&mut self, j: serde_json::Value) -> serde_json::Result<()> {
        let mut next: Self = serde_json::from_value(j)?;
        next.first_layer_time = self.first_layer_time;
        self.bbox_objects.append(&mut next.bbox_objects);
        next.bbox_objects = std::mem::take(&mut self.bbox_objects);
        *self = next;
        Ok(())
    }
}

// nlohmann stores float members as doubles before printing them.
fn as_double<S: serde::Serializer>(value: &f32, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_f64(f64::from(*value))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pixels_and_bounds() {
        let mut t = ThumbnailData::default();
        t.set(2, 3);
        assert!(t.is_valid());
        assert_eq!(t.pixels, vec![255; 24]);
        t.pixels[0] = 1;
        t.set(2, 3);
        t.set(3, 0);
        assert_eq!(t.pixels[0], 1);
        t.reset();
        assert!(!t.is_valid());
        let p = PlateBBoxData {
            first_layer_time: 1.25,
            bbox_objects: vec![BBoxData {
                id: 7,
                bbox: vec![1.5, 2.5, 4.5, 6.5],
                area: 12.3,
                layer_height: 0.2,
                name: "test".into(),
            }],
            ..Default::default()
        };
        let bytes = include_str!("../../../oracle/gcode/thumbnail.json");
        assert_eq!(serde_json::to_string(&p).unwrap(), bytes);
        let mut q = PlateBBoxData::default();
        q.from_json(serde_json::from_str(bytes).unwrap()).unwrap();
        assert_eq!(q.first_layer_time, 0.);
        assert!(q.is_valid());
    }
}
