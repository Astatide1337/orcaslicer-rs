//! Native preview. Indices in layer and move intervals are inclusive, as in libvgcode.
mod color;
mod obj;
pub use color::*;
#[cfg(feature = "desktop")]
pub mod render;
#[cfg(feature = "desktop")]
pub mod widget;
use orca_gcode::processor::{GCodeProcessor, ProcessorResult};
pub use orca_gcode::processor::{MoveType as Kind, MoveVertex as Vertex};
pub use orca_toolpath::ExtrusionRole as Role;
use std::{io::Read, path::Path};

pub const OPTIONS: [Kind; 9] = [
    Kind::Travel,
    Kind::Wipe,
    Kind::Retract,
    Kind::Unretract,
    Kind::Seam,
    Kind::ToolChange,
    Kind::ColorChange,
    Kind::PausePrint,
    Kind::CustomGCode,
];
pub const ROLES: [Role; 20] = {
    use Role::*;
    [
        None,
        Perimeter,
        ExternalPerimeter,
        OverhangPerimeter,
        InternalInfill,
        SolidInfill,
        TopSolidInfill,
        Ironing,
        BridgeInfill,
        GapFill,
        Skirt,
        SupportMaterial,
        SupportMaterialInterface,
        WipeTower,
        Custom,
        BottomSurface,
        InternalBridgeInfill,
        Brim,
        SupportTransition,
        Mixed,
    ]
};
pub fn role_id(role: Role) -> usize {
    ROLES.iter().position(|r| *r == role).unwrap()
}
fn option(k: Kind) -> Option<usize> {
    OPTIONS.iter().position(|x| *x == k)
}
fn marker(k: Kind) -> bool {
    option(k).is_some_and(|i| i >= 2)
}
#[derive(Default, Debug)]
pub struct Layer {
    pub z: f32,
    pub vertices: [usize; 2],
    pub time: [f32; 2],
    pub start: [f32; 2],
    pub unknown_colors: u32,
}
pub use orca_model::custom_gcode::{Info as Commands, Item as Tick, Type as Command};
#[derive(Default, Clone, Copy)]
pub struct MoveStats {
    pub count: usize,
    pub time: [f32; 2],
    pub distance: f32,
}
/// Model, support, flushed and tower usage in metres and grams.
#[derive(Clone, Copy, Default)]
pub struct FilamentUsage {
    pub amounts: [[f64; 2]; 4],
    pub volumes: [f64; 4],
    pub cost: f64,
}
#[derive(Default)]
pub struct Preview {
    pub exported_cost: Option<f64>,
    /// The processor's cost before rounding it for the G-code footer.
    pub material_cost: Option<f64>,
    /// Diameter and density of each filament in the processor result.
    pub filament_properties: Vec<[f32; 2]>,
    pub usage: std::collections::BTreeMap<usize, FilamentUsage>,
    pub belt_tilt: f32,
    pub belt_z_origin: f32,
    pub vertices: Vec<Vertex>,
    pub layers: Vec<Layer>,
    /// Processor clock includes preparation and delays absent from path vertices.
    pub estimated: [f64; 2],
    pub prepare: [f32; 2],
    pub total: [f32; 2],
    pub travel: [f32; 2],
    pub roles: [[f32; 2]; 20],
    pub option_stats: [MoveStats; 9],
    /// Changes of the filament and of the tool.
    pub changes: [u32; 2],
    /// Length in metres, mass in grams, indexed like ROLES.
    pub material: [(f64, f64); 20],
    pub used_roles: [bool; 20],
    pub used_options: [bool; 9],
    pub tools: Vec<Rgba>,
    pub colors: Vec<Rgba>,
    pub spiral: bool,
    pub ticks: std::collections::BTreeMap<usize, Tick>,
    pub lines: Vec<String>,
}
fn add(sum: &mut [f32; 2], v: [f32; 2]) {
    sum[0] += v[0];
    sum[1] += v[1];
}
/// Read the archive index without assuming contiguous plate numbers.
pub fn plate_numbers(path: &Path) -> Result<Vec<usize>, Box<dyn std::error::Error>> {
    if !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("3mf")) {
        return Ok(vec![1]);
    }
    let archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut plates: Vec<_> = archive
        .file_names()
        .filter_map(|name| {
            name.ok()?.strip_prefix("Metadata/plate_")?.strip_suffix(".gcode")?.parse::<usize>().ok().filter(|&i| i > 0)
        })
        .collect();
    plates.sort_unstable();
    Ok(plates)
}
impl Preview {
    /// Shows the gaps and scarf joints of the seams, which only the slicer knows, instead of the marks of the G-code.
    pub fn set_seams(&mut self, length: f32) {
        if length > 0. {
            self.option_stats[4].distance = length;
        }
    }
    pub fn total_cost(&self) -> f64 {
        self.exported_cost.unwrap_or_else(|| self.usage.values().map(|row| row.cost).sum())
    }
    pub fn estimated_seconds(&self, mode: usize) -> f32 {
        if self.estimated[mode] > 0. { self.estimated[mode] as f32 } else { self.total[mode] }
    }
    /// One-based plate number for an Orca .gcode.3mf. Never unpack archive paths.
    pub fn open(path: &Path, plate: usize) -> Result<Self, Box<dyn std::error::Error>> {
        let mut temp;
        let source = if path.extension().is_some_and(|s| s.eq_ignore_ascii_case("3mf")) {
            let mut archive = zip::ZipArchive::new(std::fs::File::open(path)?)?;
            let mut file = archive.by_name(&format!("Metadata/plate_{plate}.gcode"))?;
            temp = tempfile::NamedTempFile::new()?;
            std::io::copy(&mut file, &mut temp)?;
            temp.path()
        } else {
            path
        };
        let result = GCodeProcessor::process_file(source)?;
        let mut preview = Self::from_result(&result);
        let mut data = Vec::new();
        std::fs::File::open(source)?.read_to_end(&mut data)?;
        preview.lines = String::from_utf8_lossy(&data).lines().map(String::from).collect();
        preview.exported_cost = preview.lines.iter().find_map(|line| {
            line.strip_prefix("; total filament cost = ")?
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite() && *x >= 0.)
        });
        Ok(preview)
    }
    /// LibVGCodeWrapper.cpp starts_path and convert, then ViewerImpl::load and Layers::update.
    pub fn from_result(result: &ProcessorResult) -> Self {
        let mut p = Self {
            estimated: result.times,
            prepare: result.prepare,
            belt_tilt: result.belt_tilt,
            belt_z_origin: result.belt_z_origin,
            spiral: result.settings.spiral_vase,
            ..Default::default()
        };
        p.tools = result.settings.extruder_colors.iter().map(|s| filament(s)).collect();
        p.colors = p.tools.clone();
        let u = &result.filament.usage;
        p.changes = [u.filament_changes, result.extruder_changes];
        p.filament_properties = u.diameters.iter().zip(&u.densities).map(|(&d, &rho)| [d, rho]).collect();
        if !u.total.is_empty() {
            p.material_cost = Some(
                u.total
                    .iter()
                    .filter_map(|(&tool, volume)| {
                        let density = f64::from(*u.densities.get(tool)?);
                        let price = f64::from(*u.costs.get(tool)?);
                        Some(volume * density * 0.001 * price * 0.001)
                    })
                    .sum(),
            );
        }
        for (column, volumes) in [&u.model, &u.support, &u.flush, &u.prime_tower].into_iter().enumerate() {
            for (&tool, &volume) in volumes {
                let Some(&diameter) = u.diameters.get(tool).filter(|d| **d > 0.) else { continue };
                let Some(&density) = u.densities.get(tool) else { continue };
                let metres = volume * 0.001 / (std::f64::consts::PI * (0.5 * f64::from(diameter)).powi(2));
                let grams = volume * f64::from(density) * 0.001;
                let row = p.usage.entry(tool).or_default();
                row.amounts[column] = [metres, grams];
                row.volumes[column] = volume;
                if let Some(&price) = u.costs.get(tool) {
                    row.cost += grams * f64::from(price) * 0.001;
                }
            }
        }
        // GCodeViewer::load_as_gcode counts processor moves, not the added path starts.
        for v in result.moves.iter().filter(|v| !v.internal_only) {
            if let Some(i) = option(v.kind) {
                let stats = &mut p.option_stats[i];
                stats.count += 1;
                add(&mut stats.time, v.time);
                stats.distance +=
                    if matches!(v.kind, Kind::Retract | Kind::Unretract) { v.delta_e.abs() } else { v.travel_dist };
            }
        }
        p.option_stats[5].time = [result.load_time + result.unload_time + result.change_time; 2];
        p.set_seams(result.seam_gap + result.seam_scarf);
        for (i, r) in ROLES.iter().enumerate() {
            p.material[i] = result.filament.by_role.get(&(*r as u8)).copied().unwrap_or_default();
        }
        let mut layer = 0;
        for (i, pair) in result.moves.windows(2).enumerate() {
            let (prev, curr) = (&pair[0], &pair[1]);
            if i > 0 && prev.layer_id != curr.layer_id {
                layer += 1;
            }
            let v = Vertex { layer_id: layer, ..*curr };
            if !marker(v.kind)
                && (i == 0
                    || prev.kind != v.kind
                    || prev.role != v.role
                    || prev.mm3_per_mm != v.mm3_per_mm
                    || prev.acceleration != v.acceleration
                    || prev.jerk != v.jerk)
            {
                p.vertices.push(Vertex {
                    position: prev.position,
                    actual_feedrate: prev.actual_feedrate,
                    time: [0.; 2],
                    ..v
                });
            }
            p.vertices.push(v);
        }
        let mut open: Vec<usize> = vec![];
        let mut changed = false;
        for (i, v) in p.vertices.iter().enumerate() {
            let id = v.layer_id as usize;
            if id == p.layers.len() {
                p.layers.push(Layer { vertices: [i, i], start: p.total, ..Default::default() });
            }
            let l = &mut p.layers[id];
            l.vertices[1] = i;
            add(&mut l.time, v.time);
            add(&mut p.total, v.time);
            if let Some(i) = option(v.kind) {
                p.used_options[i] = true;
            }
            match v.kind {
                Kind::Travel => add(&mut p.travel, v.time),
                Kind::Extrude => {
                    if v.role != Role::Custom {
                        l.z = v.position[2];
                    }
                    let r = role_id(v.role);
                    p.used_roles[r] = true;
                    add(&mut p.roles[r], v.time);
                    open.clear();
                    changed = false;
                }
                Kind::ToolChange => {
                    for j in open.drain(..) {
                        p.layers[j].unknown_colors -= 1;
                    }
                    changed = true;
                }
                Kind::PausePrint | Kind::CustomGCode if !changed => {
                    l.unknown_colors += 1;
                    open.push(id);
                }
                _ => {}
            }
        }
        for v in &mut p.vertices {
            v.layer_duration = p.layers[v.layer_id as usize].time[0];
        }
        for c in &result.custom {
            let kind = match c.kind {
                Kind::ColorChange => {
                    p.colors.push(filament(&c.color));
                    Command::ColorChange
                }
                Kind::PausePrint => Command::PausePrint,
                Kind::ToolChange => Command::ToolChange,
                _ => Command::Custom,
            };
            p.insert_tick(Tick {
                print_z: c.z,
                kind,
                extruder: c.tool as u32,
                color: c.color.clone(),
                extra: String::new(),
            });
        }
        p
    }
    // IMSlider::get_tick_from_value uses lower_bound with epsilon(), and TickCode's
    // ordering ignores everything except the layer, so the first command wins.
    fn insert_tick(&mut self, mut tick: Tick) {
        let layer = self.layers.partition_point(|l| f64::from(l.z) < tick.print_z - 0.0011);
        if let Some(l) = self.layers.get(layer) {
            tick.print_z = l.z.into();
            self.ticks.entry(layer).or_insert(tick);
        }
    }
    /// The colors of the filaments in the project, which the G-code does not hold.
    pub fn set_filaments(&mut self, colors: &[String]) {
        self.tools = colors.iter().map(|s| filament(s)).collect();
        self.colors.clone_from(&self.tools);
    }
    pub fn set_commands(&mut self, commands: &Commands) {
        self.ticks.clear();
        for tick in &commands.gcodes {
            self.insert_tick(tick.clone());
        }
    }
    /// Apply edits to the plate before the host re-slices it. Preserve the plate's mode.
    pub fn write_commands(&self, commands: &mut Commands) {
        commands.gcodes = self.ticks.values().cloned().collect();
    }
    pub fn elapsed(&self, i: usize) -> Option<[f32; 2]> {
        let l = &self.layers[self.vertices.get(i)?.layer_id as usize];
        let mut t = l.start;
        for v in &self.vertices[l.vertices[0]..=i] {
            add(&mut t, v.time);
        }
        Some(t)
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub view: View,
    pub roles: [bool; 20],
    pub options: [bool; 9],
    pub layers: [usize; 2],
    pub moves: [usize; 2],
    pub top_layer_only: bool,
    pub stealth: bool,
    pub translucent: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            view: View::FeatureType,
            roles: [true; 20],
            options: [false, false, false, false, true, false, false, false, false],
            layers: [0, usize::MAX],
            moves: [0, usize::MAX],
            top_layer_only: false,
            stealth: false,
            translucent: true,
        }
    }
}
fn interval(mut x: [usize; 2], lo: usize, hi: usize) -> [usize; 2] {
    x.sort();
    x.map(|v| v.clamp(lo, hi))
}
impl Settings {
    fn visible(&self, v: &Vertex) -> bool {
        match option(v.kind) {
            Some(i) => self.options[i],
            None => v.kind == Kind::Extrude && self.roles[role_id(v.role)],
        }
    }
}
#[derive(Clone, Default)]
pub struct Frame {
    pub full: [usize; 2],
    pub enabled: [usize; 2],
    pub grey_below: usize,
    pub visible: [usize; 2],
    pub segments: Vec<usize>,
    pub markers: Vec<usize>,
    pub colors: Vec<Rgba>,
    pub range: ColorRange,
}
impl Preview {
    /// ViewerImpl.cpp update_view_full_range, update_enabled_entities.
    pub fn frame(&self, s: &Settings) -> Frame {
        let mut f = Frame::default();
        if self.layers.is_empty() {
            return f;
        }
        let v = &self.vertices;
        let [lo, hi] = interval(s.layers, 0, self.layers.len() - 1);
        let motion = |i: usize| matches!(v[i].kind, Kind::Travel | Kind::Wipe) && s.visible(&v[i]);
        if let Some(mut a) = (self.layers[lo].vertices[0]..v.len()).find(|&i| s.visible(&v[i])) {
            if a > 0 && v[a].kind == Kind::Extrude {
                a -= 1;
            }
            while a > 0 && motion(a) {
                a -= 1;
            }
            let mut b = a.max(self.layers[hi].vertices[1]);
            while b > a && !s.visible(&v[b]) {
                b -= 1;
            }
            while b + 1 < v.len() && motion(b) && v[b + 1].kind == v[b].kind {
                b += 1;
            }
            if a != b {
                f.full = [a, b];
            }
            f.enabled = f.full;
            if s.top_layer_only {
                let mut first = (self.layers[hi].vertices[0].max(f.full[0])..v.len())
                    .find(|&i| s.visible(&v[i]))
                    .unwrap_or(v.len());
                if first != f.full[0] {
                    first = first.saturating_sub(1);
                }
                if self.spiral && lo > 0 && lo == hi {
                    first = first.saturating_sub(1);
                }
                f.enabled = [first, f.full[1]];
                f.enabled.sort();
            }
        }
        f.visible = interval(s.moves, f.enabled[0], f.enabled[1]);
        if s.top_layer_only && f.full[1] != f.visible[1] {
            f.grey_below = hi;
        }
        let [mut a, mut b] = f.visible;
        if s.top_layer_only {
            a = f.full[0];
        }
        if marker(v[b].kind) && b + 1 < v.len() {
            b += 1;
        }
        if self.spiral && lo == hi && lo > 0 {
            a = a.saturating_sub(1);
        }
        f.range = self.color_range(s);
        f.colors = v.iter().map(|x| self.color(s, &f.range, x)).collect();
        let mut transparent = vec![];
        for i in a..b {
            if !s.visible(&v[i]) {
                continue;
            }
            if marker(v[i].kind) {
                f.markers.push(i);
            } else if v[i].kind == v[i + 1].kind && v[i].position != v[i + 1].position {
                if f.colors[i][3] == 255 {
                    f.segments.push(i);
                } else {
                    transparent.push(i);
                }
            }
        }
        f.segments.extend(transparent);
        f
    }
}
