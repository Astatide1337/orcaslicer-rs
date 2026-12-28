//! GCode/GCodeStatistics.cpp
use crate::GCodeError;
use orca_toolpath::ExtrusionRole;
use serde::{Serialize, Serializer, ser::SerializeMap};
use std::{
    collections::BTreeMap,
    f64::consts::PI,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Statistics {
    pub time: f64,
    pub prepare_time: f32,
    pub travel_distance: f32,
    pub filament_changes: u32,
    pub diameters: Vec<f32>,
    pub densities: Vec<f32>,
    pub costs: Vec<f32>,
    pub total: BTreeMap<usize, f64>,
    pub model: BTreeMap<usize, f64>,
    pub support: BTreeMap<usize, f64>,
    pub prime_tower: BTreeMap<usize, f64>,
    pub flush: BTreeMap<usize, f64>,
    pub objects: Vec<ObjectUsage>,
}
pub struct ObjectUsage {
    pub name: String,
    pub instance: i32,
    pub volume: f64,
    pub mass: f64,
    pub support_volume: f64,
    pub support_mass: f64,
}
pub struct MoveUsage {
    pub layer: usize,
    pub travel: bool,
    pub extrusion: bool,
    pub internal_only: bool,
    pub role: ExtrusionRole,
    pub tool: usize,
    pub z: f32,
    pub delta_e: f32,
    pub time: f32,
}
#[derive(Serialize, Default, Copy, Clone)]
struct Usage {
    time: f64,
    volume: f64,
    weight: f64,
}
fn rounded(v: f64, scale: f64) -> f64 {
    (v * scale).round() / scale
}
impl Usage {
    fn add(&mut self, v: Self) {
        self.time += v.time;
        self.volume += v.volume;
        self.weight += v.weight;
    }
    fn rounded(self) -> Self {
        Self {
            time: rounded(self.time, 1000.),
            volume: rounded(self.volume, 1000.),
            weight: rounded(self.weight, 10000.),
        }
    }
}
#[derive(Default)]
struct Features(BTreeMap<u8, (&'static str, Usage)>);
impl Features {
    fn add(&mut self, r: ExtrusionRole, v: Usage) {
        self.0.entry(r as u8).or_insert((r.name(), Usage::default())).1.add(v);
    }
}
impl Serialize for Features {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(Some(self.0.len()))?;
        for (name, usage) in self.0.values() {
            m.serialize_entry(name, &usage.rounded())?;
        }
        m.end()
    }
}
#[derive(Serialize, Default)]
struct Layer {
    z: f64,
    time: f64,
    travel_time: f64,
    volume: f64,
    weight: f64,
    features: Features,
}
#[derive(Serialize)]
struct Material {
    volume: f64,
    weight: f64,
}
#[derive(Serialize)]
struct Filament {
    id: usize,
    length: f64,
    volume: f64,
    weight: f64,
    cost: f64,
    model: Material,
    support: Material,
    prime_tower: Material,
    flush: Material,
}
#[derive(Serialize, Default)]
struct Summary {
    time: f64,
    prepare_time: f64,
    travel_time: f64,
    travel_distance: f64,
    layer_count: usize,
    volume: f64,
    weight: f64,
    filament_cost: f64,
    filament_changes: u32,
    filaments: Vec<Filament>,
    features: Features,
}
#[derive(Serialize)]
struct Object<'a> {
    name: &'a str,
    instance: i32,
    volume: f64,
    weight: f64,
    support_volume: f64,
    support_weight: f64,
}
#[derive(Serialize)]
struct Units {
    time: &'static str,
    length: &'static str,
    volume: &'static str,
    weight: &'static str,
}
#[derive(Serialize)]
struct Report<'a> {
    version: u32,
    generator: &'static str,
    units: Units,
    summary: Summary,
    layers: Vec<Layer>,
    objects: Vec<Object<'a>>,
}
impl Statistics {
    fn weight(&self, i: usize, v: f64) -> f64 {
        let density = self.densities.get(i).copied().filter(|&x| x > 0.).unwrap_or(1.245);
        0.001 * v * f64::from(density)
    }
    fn radius_squared(&self, i: usize) -> f64 {
        let r = 0.5 * f64::from(self.diameters[i]);
        r * r
    }
    pub fn json(&self, moves: impl IntoIterator<Item = MoveUsage>) -> String {
        let mut layers = Vec::new();
        let mut summary = Summary::default();
        for m in moves {
            if layers.len() <= m.layer {
                layers.resize_with(m.layer + 1, Layer::default);
            }
            let l = &mut layers[m.layer];
            let time = f64::from(m.time);
            l.time += time;
            if m.travel {
                l.travel_time += time;
                summary.travel_time += time;
            }
            if !m.extrusion || m.internal_only {
                continue;
            }
            if m.role != ExtrusionRole::Custom {
                l.z = f64::from(m.z);
            }
            let volume = f64::from(m.delta_e) * PI * self.radius_squared(m.tool);
            let weight = self.weight(m.tool, volume);
            l.volume += volume;
            l.weight += weight;
            let usage = Usage { time, volume, weight };
            l.features.add(m.role, usage);
            summary.features.add(m.role, usage);
        }
        for (&i, &v) in &self.total {
            let usage = |map: &BTreeMap<usize, f64>| {
                let volume = map.get(&i).copied().unwrap_or(0.);
                Material { volume: rounded(volume, 1000.), weight: rounded(self.weight(i, volume), 10000.) }
            };
            let weight = self.weight(i, v);
            let cost = self.costs.get(i).map_or(0., |&c| 0.001 * weight * f64::from(c));
            summary.volume += v;
            summary.weight += weight;
            summary.filament_cost += cost;
            summary.filaments.push(Filament {
                id: i + 1,
                length: rounded(v / (PI * self.radius_squared(i)), 100.),
                volume: rounded(v, 1000.),
                weight: rounded(weight, 10000.),
                cost: rounded(cost, 100.),
                model: usage(&self.model),
                support: usage(&self.support),
                prime_tower: usage(&self.prime_tower),
                flush: usage(&self.flush),
            });
        }
        summary.time = rounded(self.time, 1000.);
        summary.prepare_time = rounded(self.prepare_time.into(), 1000.);
        summary.travel_time = rounded(summary.travel_time, 1000.);
        summary.travel_distance = rounded(self.travel_distance.into(), 100.);
        summary.layer_count = layers.len();
        summary.volume = rounded(summary.volume, 1000.);
        summary.weight = rounded(summary.weight, 10000.);
        summary.filament_cost = rounded(summary.filament_cost, 100.);
        summary.filament_changes = self.filament_changes;
        for l in &mut layers {
            l.z = rounded(l.z, 1000.);
            l.time = rounded(l.time, 1000.);
            l.travel_time = rounded(l.travel_time, 1000.);
            l.volume = rounded(l.volume, 1000.);
            l.weight = rounded(l.weight, 10000.);
        }
        let objects = self
            .objects
            .iter()
            .map(|o| Object {
                name: &o.name,
                instance: o.instance,
                volume: rounded(o.volume, 1000.),
                weight: rounded(0.001 * o.mass, 10000.),
                support_volume: rounded(o.support_volume, 1000.),
                support_weight: rounded(0.001 * o.support_mass, 10000.),
            })
            .collect();
        let report = Report {
            version: 1,
            generator: concat!("OrcaSlicer ", env!("CARGO_PKG_VERSION")),
            units: Units { time: "s", length: "mm", volume: "mm3", weight: "g" },
            summary,
            layers,
            objects,
        };
        orca_config::nlohmann::to_string_pretty(&report, "  ")
    }
    pub fn export(&self, path: &Path, moves: impl IntoIterator<Item = MoveUsage>) -> Result<(), GCodeError> {
        std::fs::write(path, self.json(moves))
            .map_err(|_| GCodeError(format!("Failed to write the G-code statistics to {}.", path.display())))
    }
}
pub fn statistics_path(gcode: &Path) -> PathBuf {
    gcode.with_extension("statistics.json")
}
