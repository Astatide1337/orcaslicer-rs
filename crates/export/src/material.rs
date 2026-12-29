//! MaterialType.cpp and what the brim takes from it and from the speeds of the objects.
use crate::plate::has_extrusions;
use orca_config::DynamicConfig;
use orca_config::option::{Value, get_at};
use orca_geometry::{BoundingBoxf3, Point, Polygon, Scale, diff, make_counter_clockwise};
use orca_model::ModelVolume;
use orca_slicer::print::{PrintObject, PrintSettings};

#[derive(Clone, Copy, Debug)]
pub struct MaterialType {
    pub name: &'static str,
    pub temperature: (i32, i32),
    pub chamber: (i32, i32),
    pub adhesion: f64,
    pub yield_strength: f64,
    pub thermal_length: f64,
}

#[rustfmt::skip]
pub const ALL: &[MaterialType] = &[
    MaterialType { name: "ABS", temperature: (190, 300), chamber: (50, 65), adhesion: 1.0, yield_strength: 0.1, thermal_length: 100.0 },
    MaterialType { name: "ABS-CF", temperature: (220, 300), chamber: (50, 65), adhesion: 1.0, yield_strength: 0.1, thermal_length: 100.0 },
    MaterialType { name: "ABS-GF", temperature: (240, 280), chamber: (50, 65), adhesion: 1.0, yield_strength: 0.1, thermal_length: 100.0 },
    MaterialType { name: "ASA", temperature: (220, 300), chamber: (50, 65), adhesion: 1.0, yield_strength: 0.1, thermal_length: 100.0 },
    MaterialType { name: "ASA-CF", temperature: (230, 300), chamber: (50, 65), adhesion: 1.0, yield_strength: 0.1, thermal_length: 100.0 },
    MaterialType { name: "ASA-GF", temperature: (240, 300), chamber: (50, 65), adhesion: 1.0, yield_strength: 0.1, thermal_length: 100.0 },
    MaterialType { name: "ASA-AERO", temperature: (240, 280), chamber: (50, 65), adhesion: 1.0, yield_strength: 0.1, thermal_length: 100.0 },
    MaterialType { name: "BVOH", temperature: (190, 240), chamber: (0, 70), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "CoPE", temperature: (190, 240), chamber: (0, 45), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "EVA", temperature: (175, 220), chamber: (0, 50), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "FLEX", temperature: (210, 230), chamber: (0, 50), adhesion: 0.5, yield_strength: 0.02, thermal_length: 1000.0 },
    MaterialType { name: "HIPS", temperature: (220, 270), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PA", temperature: (235, 280), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA-CF", temperature: (240, 315), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA-GF", temperature: (240, 290), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA6", temperature: (260, 300), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA6-CF", temperature: (230, 300), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA6-GF", temperature: (260, 300), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA11", temperature: (275, 295), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA11-CF", temperature: (275, 295), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA11-GF", temperature: (275, 295), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA12", temperature: (250, 270), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA12-CF", temperature: (250, 300), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PA12-GF", temperature: (255, 270), chamber: (50, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 100.0 },
    MaterialType { name: "PAHT", temperature: (260, 310), chamber: (55, 65), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PAHT-CF", temperature: (270, 310), chamber: (55, 65), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PAHT-GF", temperature: (270, 310), chamber: (55, 65), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PC", temperature: (240, 300), chamber: (60, 70), adhesion: 1.0, yield_strength: 0.02, thermal_length: 40.0 },
    MaterialType { name: "PC-ABS", temperature: (230, 270), chamber: (60, 70), adhesion: 1.0, yield_strength: 0.02, thermal_length: 80.0 },
    MaterialType { name: "PC-CF", temperature: (270, 295), chamber: (60, 70), adhesion: 1.0, yield_strength: 0.02, thermal_length: 80.0 },
    MaterialType { name: "PC-PBT", temperature: (260, 300), chamber: (60, 70), adhesion: 1.0, yield_strength: 0.02, thermal_length: 40.0 },
    MaterialType { name: "PCL", temperature: (130, 170), chamber: (0, 45), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PCTG", temperature: (220, 300), chamber: (0, 55), adhesion: 2.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PE", temperature: (175, 260), chamber: (45, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PE-CF", temperature: (175, 260), chamber: (45, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PE-GF", temperature: (230, 270), chamber: (45, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEI-1010", temperature: (370, 430), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEI-1010-CF", temperature: (380, 430), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEI-1010-GF", temperature: (380, 430), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEI-9085", temperature: (350, 390), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEI-9085-CF", temperature: (365, 390), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEI-9085-GF", temperature: (370, 390), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEEK", temperature: (350, 460), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEEK-CF", temperature: (380, 410), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEEK-GF", temperature: (375, 410), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEKK", temperature: (325, 400), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PEKK-CF", temperature: (360, 400), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PES", temperature: (340, 390), chamber: (80, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PET", temperature: (200, 290), chamber: (0, 55), adhesion: 2.0, yield_strength: 0.3, thermal_length: 100.0 },
    MaterialType { name: "PET-CF", temperature: (240, 320), chamber: (0, 55), adhesion: 2.0, yield_strength: 0.3, thermal_length: 100.0 },
    MaterialType { name: "PET-GF", temperature: (280, 320), chamber: (0, 55), adhesion: 2.0, yield_strength: 0.3, thermal_length: 100.0 },
    MaterialType { name: "PETG", temperature: (190, 260), chamber: (0, 55), adhesion: 2.0, yield_strength: 0.3, thermal_length: 100.0 },
    MaterialType { name: "PETG-CF", temperature: (230, 290), chamber: (0, 55), adhesion: 1.0, yield_strength: 0.3, thermal_length: 100.0 },
    MaterialType { name: "PETG-GF", temperature: (210, 270), chamber: (0, 55), adhesion: 1.0, yield_strength: 0.3, thermal_length: 100.0 },
    MaterialType { name: "PHA", temperature: (190, 250), chamber: (0, 55), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PI", temperature: (390, 410), chamber: (90, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PLA", temperature: (180, 240), chamber: (0, 45), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PLA-AERO", temperature: (220, 270), chamber: (0, 55), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PLA-CF", temperature: (190, 250), chamber: (0, 50), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "POM", temperature: (210, 250), chamber: (50, 65), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PP", temperature: (200, 240), chamber: (45, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PP-CF", temperature: (210, 250), chamber: (45, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PP-GF", temperature: (220, 260), chamber: (45, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PPA-CF", temperature: (260, 300), chamber: (55, 70), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PPA-GF", temperature: (260, 290), chamber: (55, 70), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PPS", temperature: (300, 345), chamber: (90, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PPS-CF", temperature: (295, 350), chamber: (90, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PPSU", temperature: (360, 420), chamber: (90, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PSU", temperature: (350, 380), chamber: (90, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PVA", temperature: (185, 250), chamber: (0, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PVB", temperature: (190, 250), chamber: (0, 55), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "PVDF", temperature: (245, 265), chamber: (40, 60), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "SBS", temperature: (195, 250), chamber: (0, 55), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "TPI", temperature: (420, 445), chamber: (90, 100), adhesion: 1.0, yield_strength: 0.02, thermal_length: 200.0 },
    MaterialType { name: "TPS", temperature: (230, 290), chamber: (0, 50), adhesion: 0.5, yield_strength: 0.02, thermal_length: 1000.0 },
    MaterialType { name: "TPU", temperature: (175, 260), chamber: (0, 50), adhesion: 0.5, yield_strength: 0.02, thermal_length: 1000.0 },
];

impl MaterialType {
    pub fn find(name: &str) -> Option<&'static Self> {
        ALL.iter().find(|m| m.name == name)
    }
}

/// The material of a volume, if its filament exists.
fn of_volume(settings: &PrintSettings, object: &PrintObject, volume: &ModelVolume) -> Option<&'static MaterialType> {
    let filament = usize::try_from(volume.extruder_id(&object.model.config)).ok()?;
    if filament > settings.config.filament_diameter.len() {
        return None;
    }
    let types = settings.full_config.strings("filament_type")?;
    MaterialType::find(get_at(types, filament.saturating_sub(1)).as_str())
}

/// How well the last volume that prints on the first layer sticks to the bed.
pub fn adhesion(settings: &PrintSettings, object: &PrintObject) -> f64 {
    let regions = object.layers[0].regions.iter().zip(&object.regions.all).filter(|(r, _)| has_extrusions(r));
    let filaments: Vec<_> = regions.map(|(_, r)| r.config.outer_wall_filament_id).collect();
    let volumes =
        object.model.volumes.iter().filter(|v| !v.kind.is_precise_seam_strong() && !v.kind.is_precise_seam_weak());
    let mut first = volumes.filter(|v| filaments.contains(&v.extruder_id(&object.model.config)));
    let known = |v: &&ModelVolume| {
        let filament = v.extruder_id(&object.model.config);
        filament >= 0 && filament as usize <= settings.config.filament_diameter.len()
    };
    first.rfind(known).and_then(|v| of_volume(settings, object, v)).map_or(1., |m| m.adhesion)
}

pub fn group_thermal_length(settings: &PrintSettings, object: &PrintObject, volumes: &[usize]) -> f64 {
    let length = |i: &usize| of_volume(settings, object, &object.model.volumes[*i]).map_or(200., |m| m.thermal_length);
    volumes.iter().map(length).fold(1250., f64::min)
}

/// The height of the parts of a group as the first instance places them.
pub fn group_height(object: &PrintObject, volumes: &[usize]) -> f64 {
    let instance = object.model.instances.first().map(|i| i.transform).unwrap_or_default();
    let mut bounds = BoundingBoxf3::default();
    for volume in volumes.iter().map(|i| &object.model.volumes[*i]).filter(|v| v.is_model_part()) {
        let place = instance.compose(volume.transform);
        for p in volume.mesh.vertices() {
            bounds.merge(place.transform_point(p.map(f64::from)));
        }
    }
    bounds.size()[2]
}

fn first(config: &DynamicConfig, key: &str) -> Option<f64> {
    match &config.get(key)?.value {
        Value::Float(v) => Some(*v),
        Value::Floats(v) => v.first().copied(),
        _ => None,
    }
}

/// `Model::printSpeedMap`: the speeds of the whole print, for the brim against tipping.
pub struct SpeedTable {
    inner_wall: f64,
    outer_wall: f64,
    /// Sparse infill, solid infill, top surface and support.
    others: [f64; 4],
}
const OTHERS: [&str; 4] = ["sparse_infill_speed", "internal_solid_infill_speed", "top_surface_speed", "support_speed"];

impl SpeedTable {
    pub fn new(config: &DynamicConfig) -> Self {
        let speed = |key| first(config, key).unwrap_or(0.);
        Self { inner_wall: speed("inner_wall_speed"), outer_wall: speed("outer_wall_speed"), others: OTHERS.map(speed) }
    }
    /// The highest speed of an object with its own settings.
    pub fn max_for(&self, object: &DynamicConfig) -> f64 {
        let highest = |inner: f64, outer: f64, others: [f64; 4]| others.into_iter().fold(inner.max(outer), f64::max);
        if object.is_empty() {
            return highest(self.inner_wall, self.outer_wall, self.others).max(0.);
        }
        let (mut inner, mut outer, mut others) = (self.inner_wall, self.outer_wall, self.others);
        if let Some(speed) = first(object, "inner_wall_speed") {
            inner = speed;
            outer = self.outer_wall / self.inner_wall * inner;
        }
        if let Some(speed) = first(object, "outer_wall_speed") {
            outer = speed;
        }
        for (speed, key) in others.iter_mut().zip(OTHERS) {
            *speed = first(object, key).unwrap_or(*speed);
        }
        let small = |key: &str, base: f64| match &object.get(key)?.value {
            Value::FloatOrPercent(v) => Some(v.abs_value(base)),
            Value::FloatsOrPercents(v) => Some(v.first()?.abs_value(base)),
            _ => None,
        };
        let walls = small("small_perimeter_speed", outer).unwrap_or(0.);
        let supports = small("small_support_perimeter_speed", others[3]).unwrap_or(0.);
        // `std::max` keeps a first value that is not a number, so an unset speed hides those after it.
        let [infill, solid, top, support] = others;
        let speeds = [inner, outer, infill, solid, top, support, walls, supports];
        match speeds.into_iter().rfold(-1., |rest, speed| if speed < rest { rest } else { speed }) {
            speed if speed <= 0. => 250.,
            speed => speed,
        }
    }
}

/// What every extruder reaches of the bed.
pub fn beds(settings: &PrintSettings) -> Vec<Vec<Polygon>> {
    let c = &settings.config;
    let area = |points: &[[f64; 2]]| {
        Polygon::new(points.iter().map(|p| Point::new_scale(settings.scale, p[0], p[1])).collect())
    };
    if !c.extruder_printable_area.is_empty() {
        return c.extruder_printable_area.iter().map(|a| vec![area(a)]).collect();
    }
    let mut bed = if settings.scale == Scale::Standard {
        Polygon::new(settings.full_config.get_bed_shape_with_share(true))
    } else {
        area(&make_counter_clockwise(&c.printable_area, settings.scale))
    };
    let excluded: Vec<_> = c.bed_exclude_area.chunks_exact(4).map(area).collect();
    if !excluded.is_empty() {
        bed = diff(&bed, &excluded).into_iter().next().unwrap_or_default();
    }
    vec![vec![bed]; c.nozzle_diameter.len()]
}
