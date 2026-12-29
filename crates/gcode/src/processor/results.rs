use super::*;
use crate::statistics::MoveUsage;
pub type Point = [f64; 3];
pub type MassLocator = Box<dyn FnMut(Point, bool) -> (Option<usize>, Option<usize>) + Send>;
#[derive(Default, Clone, Copy, Debug)]
pub struct Sum {
    pub mass: f64,
    pub volume: f64,
    pub moment: Point,
    pub second: Point,
    pub cross: Point,
}
impl Sum {
    fn add(&mut self, x: Sum) {
        self.mass += x.mass;
        self.volume += x.volume;
        for i in 0..3 {
            self.moment[i] += x.moment[i];
            self.second[i] += x.second[i];
            self.cross[i] += x.cross[i];
        }
    }
    fn segment(a: Point, b: Point, mass: f64, volume: f64) -> Self {
        Self {
            mass,
            volume,
            moment: std::array::from_fn(|i| 0.5 * mass * (a[i] + b[i])),
            second: std::array::from_fn(|i| mass / 3. * (a[i] * a[i] + a[i] * b[i] + b[i] * b[i])),
            cross: [(0, 1), (0, 2), (1, 2)]
                .map(|(i, j)| mass / 6. * (2. * (a[i] * a[j]) + a[i] * b[j] + b[i] * a[j] + 2. * (b[i] * b[j]))),
        }
    }
}
#[derive(Default)]
pub struct ObjectMass {
    pub layers: Vec<Sum>,
    pub extent: Option<[Point; 2]>,
    pub belt_extent: Option<[Point; 2]>,
    pub assembly: bool,
    pub name: String,
    pub instance: Option<i32>,
}
fn bounds(a: Point, b: Point, h: Point) -> [Point; 2] {
    [std::array::from_fn(|i| a[i].min(b[i]) - h[i]), std::array::from_fn(|i| a[i].max(b[i]) + h[i])]
}
impl ObjectMass {
    fn add(&mut self, layer: usize, sum: Sum, extent: [Point; 2], belt: Option<[Point; 2]>) {
        if self.layers.len() <= layer {
            self.layers.resize(layer + 1, Sum::default());
        }
        self.layers[layer].add(sum);
        for (dst, src) in [(&mut self.extent, Some(extent)), (&mut self.belt_extent, belt)] {
            if let Some(src) = src {
                let e = dst.get_or_insert(src);
                for i in 0..3 {
                    e[0][i] = e[0][i].min(src[0][i]);
                    e[1][i] = e[1][i].max(src[1][i]);
                }
            }
        }
    }
    pub fn total(&self) -> Sum {
        self.layers.last().copied().unwrap_or_default()
    }
    fn accumulate(&mut self) {
        for i in 1..self.layers.len() {
            let prev = self.layers[i - 1];
            self.layers[i].add(prev);
        }
    }
}

#[derive(Debug)]
pub struct SliceWarning {
    pub level: u8,
    pub message: &'static str,
    pub code: &'static str,
    pub params: Vec<String>,
}
impl GCodeProcessor {
    pub(super) fn add_mass(&mut self, id: usize, volume: f32) {
        let role = self.current.role;
        if volume <= 0. || matches!(role, Role::None | Role::Skirt | Role::WipeTower | Role::Custom | Role::Mixed) {
            return;
        }
        let density = self.result.filament.usage.densities[id];
        let mass = volume as f64 * if density > 0. { density } else { 1.245 } as f64;
        let h = 0.5 * self.current.height as f64;
        let offset = self.preview_offset();
        let offset = [
            self.plate_offset[0] + offset[0] as f32 as f64,
            self.plate_offset[1] + offset[1] as f32 as f64,
            -(self.config.z_offset as f32 as f64) - h,
        ];
        let a = std::array::from_fn(|i| self.pos.start[i] + offset[i]);
        let b = std::array::from_fn(|i| self.pos.end[i] + offset[i]);
        let sum = Sum::segment(a, b, mass, volume as f64);
        let extent = bounds(a, b, [0., 0., h]);
        let belt = self.config.belt_printer.then(|| {
            let t = &self.belt;
            bounds(t.transform_point(a), t.transform_point(b), t.transform_point([0., 0., h]).map(f64::abs))
        });
        let layer = self.status.layer.saturating_sub(1) as usize;
        self.result.plate_mass.add(layer, sum, extent, belt);
        if role == Role::Brim {
            return;
        }
        let Some(locate) = &mut self.mass_locator else { return };
        let mut center = std::array::from_fn(|i| 0.5 * (a[i] + b[i]));
        center[2] += h;
        let (object, body) = locate(center, role.is_support());
        let add = |list: &mut Vec<ObjectMass>, id: Option<usize>| {
            if let Some(id) = id {
                if list.len() <= id {
                    list.resize_with(id + 1, ObjectMass::default);
                }
                list[id].add(layer, sum, extent, belt);
            }
        };
        if role.is_support() {
            add(&mut self.result.support_masses, object);
        } else {
            add(&mut self.result.object_masses, object);
            add(&mut self.result.body_masses, body);
        }
    }
    pub(super) fn finish_results(&mut self) {
        let r = &mut self.result;
        for m in std::iter::once(&mut r.plate_mass)
            .chain(&mut r.object_masses)
            .chain(&mut r.body_masses)
            .chain(&mut r.support_masses)
        {
            m.accumulate();
        }
        r.filament.usage.objects = r
            .object_masses
            .iter()
            .enumerate()
            .map(|(i, object)| {
                let part = object.total();
                let support = r.support_masses.get(i).map(ObjectMass::total).unwrap_or_default();
                crate::statistics::ObjectUsage {
                    name: object.name.clone(),
                    instance: object.instance.unwrap_or(-1),
                    volume: part.volume,
                    mass: part.mass,
                    support_volume: support.volume,
                    support_mass: support.mass,
                }
            })
            .collect();
        let c = &self.config;
        let mut hot = vec![];
        let mut soft = vec![];
        for &id in r.filament.usage.total.keys() {
            let t = *get_at(&c.temperature_vitrification, id);
            if self.status.bed != 0 && t != 0 && self.status.bed >= t {
                hot.push(id.to_string());
            }
            let nozzle = c.filament_map.get(id).and_then(|&i| c.nozzle_type.get((i - 1) as usize));
            if let Some(&kind) = nozzle {
                // resources/info/nozzle_info.json in 2.5.5
                let hrc = if c.nozzle_hrc > 0 {
                    c.nozzle_hrc
                } else {
                    [0, 55, 20, 85, 2, 55].get(kind as usize).copied().unwrap_or(0)
                };
                if hrc != 0 && hrc < *get_at(&c.required_nozzle_HRC, id) {
                    soft.push(id.to_string());
                }
            }
        }
        let mut warn = |level, message, code, params| r.warnings.push(SliceWarning { level, message, code, params });
        if !hot.is_empty() {
            warn(3, "bed_temperature_too_high_than_filament", "1000C001", hot);
        }
        if !soft.is_empty() {
            warn(3, "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc", "1000C002", soft);
        }
        if !self.support_traditional_timelapse {
            for (level, code) in [(2, "10018003"), (3, "1000C003")] {
                warn(level, "not_support_traditional_timelapse", code, vec![]);
            }
        }
        for (bit, code) in [(1, "10014001"), (2, "10014002")] {
            if self.timelapse_warning & bit != 0 {
                warn(1, "not_generate_timelapse", code, vec![]);
            }
        }
        if self.timelapse_warning & 4 != 0 {
            warn(2, "smooth_timelapse_without_prime_tower", "10018004", vec![]);
        }
    }
}
impl ProcessorResult {
    pub fn statistics_json(&self) -> String {
        self.filament.usage.json(self.moves.iter().map(|v| MoveUsage {
            layer: v.layer_id as usize,
            travel: v.kind == MoveType::Travel,
            extrusion: v.kind == MoveType::Extrude,
            internal_only: v.internal_only,
            role: v.role,
            tool: v.tool as usize,
            z: v.position[2],
            delta_e: v.delta_e,
            time: v.time[0],
        }))
    }
}

#[derive(Default)]
pub struct SettingsIds {
    pub print: String,
    pub printer: String,
    pub filament: Vec<String>,
}
#[derive(Default)]
pub struct PreviewSettings {
    pub ids: SettingsIds,
    pub printable_area: Vec<[f64; 2]>,
    pub bed_exclude_area: Vec<[f64; 2]>,
    pub wrapping_exclude_area: Vec<[f64; 2]>,
    pub printable_height: f32,
    pub z_offset: f32,
    pub machine_frame_transform_active: bool,
    pub spiral_vase: bool,
    pub filaments_count: usize,
    pub backtrace_enabled: bool,
    pub bed_type: Option<orca_config::enums::BedType>,
    pub extruder_colors: Vec<String>,
    pub nozzle_hrc: i32,
    pub required_nozzle_hrc: Vec<i32>,
    pub vitrification: Vec<i32>,
    pub printer_extruder_id: Vec<i32>,
    pub nozzle_type: Vec<i32>,
    pub extruder_type: Vec<i32>,
    pub printer_extruder_variant: Vec<String>,
}
impl PreviewSettings {
    pub(super) fn new(c: &PrintConfig) -> Self {
        let n = c.filament_diameter.len();
        let xl = c.printer_notes.contains("PRINTER_VENDOR_PRUSA3D") && c.printer_notes.contains("PRINTER_MODEL_XL");
        Self {
            printable_height: c.printable_height as f32,
            z_offset: c.z_offset as f32,
            machine_frame_transform_active: crate::kinematics::MachineFrameTransform::new(c).is_active(),
            spiral_vase: c.spiral_mode,
            filaments_count: n,
            backtrace_enabled: c.ooze_prevention
                && c.preheat_time > 0.
                && (xl || (!c.single_extruder_multi_material && n > 1)),
            nozzle_hrc: c.nozzle_hrc,
            required_nozzle_hrc: (0..n).map(|i| *get_at(&c.required_nozzle_HRC, i)).collect(),
            vitrification: (0..n).map(|i| *get_at(&c.temperature_vitrification, i)).collect(),
            printer_extruder_id: c.printer_extruder_id.clone(),
            nozzle_type: c.nozzle_type.clone(),
            extruder_type: c.extruder_type.clone(),
            printer_extruder_variant: c.printer_extruder_variant.clone(),
            ..Default::default()
        }
    }
    pub(super) fn load(&mut self, d: &orca_config::DynamicConfig, config: &PrintConfig) {
        self.ids = SettingsIds {
            print: d.string("print_settings_id").unwrap_or_default().into(),
            printer: d.string("printer_settings_id").unwrap_or_default().into(),
            filament: d.strings("filament_settings_id").unwrap_or_default().to_vec(),
        };
        // process_file applies FullPrintConfig defaults before loading the file.
        self.printable_area.clone_from(&config.printable_area);
        let p = &mut self.printable_area;
        if p.iter().zip(p.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum::<f64>() < 0. {
            p.reverse();
        }
        self.bed_exclude_area = d.points("bed_exclude_area").to_vec();
        self.wrapping_exclude_area = d.points("wrapping_exclude_area").to_vec();
        self.bed_type = d.enumeration("curr_bed_type");
        self.extruder_colors = vec!["#FF8000".into(); self.filaments_count];
        self.machine_frame_transform_active = false;
        self.backtrace_enabled = false;
    }
}
impl ProcessorResult {
    pub fn custom_gcode_times(&self, mode: usize, remaining: bool) -> Vec<(MoveType, f32, f32)> {
        let Some(items) = self.custom_times.get(mode) else { return vec![] };
        let mut total = 0f32;
        items
            .iter()
            .map(|&(kind, t)| {
                let left = if remaining { (self.times[mode] - total as f64) as f32 } else { 0. };
                total += t;
                (kind, t, left)
            })
            .collect()
    }
}
