//! slic3r/GUI/PartPlate.cpp, null Plater branch.
use super::*;
use orca_config::enums::{ConfigEnum, FilamentMapMode};
use orca_config::{DynamicConfig, Value};
use orca_geometry::{BoundingBox, Polygon, Safety, Scale, intersection_clipped};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
#[derive(Clone, Debug, Default)]
pub struct Shapes {
    pub bed: Vec<[f64; 2]>,
    pub excluded: Vec<[f64; 2]>,
    pub areas: Vec<Vec<[f64; 2]>>,
    pub heights: Vec<f64>,
    pub scale: Scale,
}
impl Shapes {
    /// The bed and the reach of every nozzle.
    pub fn read(c: &DynamicConfig) -> Self {
        let points = |key| c.points(key).to_vec();
        let mut bed = points("printable_area");
        let next = |i: usize| bed[(i + 1) % bed.len()];
        let area: f64 = (0..bed.len()).map(|i| bed[i][0] * next(i)[1] - bed[i][1] * next(i)[0]).sum();
        if area < 0. {
            bed.reverse();
        }
        let areas = match c.get("extruder_printable_area").map(|o| &o.value) {
            Some(Value::PointsGroups(g)) => g.clone(),
            _ => vec![],
        };
        let heights = c.floats("extruder_printable_height").unwrap_or_default().to_vec();
        Self { bed, excluded: points("bed_exclude_area"), areas, heights, ..Default::default() }
    }
}
#[derive(Clone)]
pub struct PartPlate {
    pub index: usize,
    /// The number of its print, which it keeps when plates before it come and go.
    print: usize,
    pub origin: [f64; 3],
    pub size: [f64; 3],
    pub volume: BuildVolume,
    pub scale: Scale,
    pub locked: bool,
    pub name: String,
    pub config: DynamicConfig,
    pub(crate) metadata: BTreeMap<String, String>,
    pub(crate) members: BTreeSet<Key>,
    pub(crate) outside: BTreeSet<Key>,
    excluded: Vec<Polygon>,
}
impl PartPlate {
    pub fn print(&self) -> usize {
        self.print
    }
    pub fn new(index: usize, origin: [f64; 3], size: [f64; 3], s: &Shapes) -> Self {
        static PRINTS: AtomicUsize = AtomicUsize::new(0);
        let mut plate = Self {
            index,
            print: PRINTS.fetch_add(1, Ordering::Relaxed),
            origin,
            size,
            scale: s.scale,
            volume: BuildVolume::new(&[], size[2], &[], &[], s.scale),
            locked: false,
            name: String::new(),
            config: Default::default(),
            metadata: Default::default(),
            members: Default::default(),
            outside: Default::default(),
            excluded: vec![],
        };
        let mode = Value::Enum(FilamentMapMode::AutoForFlush.to_i32());
        plate.config.set("filament_map_mode", mode).expect("a setting of this kind");
        plate.set_shape(s);
        plate
    }
    pub fn set_shape(&mut self, s: &Shapes) {
        let shift =
            |a: &[[f64; 2]]| a.iter().map(|p| [p[0] + self.origin[0], p[1] + self.origin[1]]).collect::<Vec<_>>();
        self.scale = s.scale;
        self.volume = BuildVolume::new(
            &shift(&s.bed),
            self.size[2],
            &s.areas.iter().map(|v| shift(v)).collect::<Vec<_>>(),
            &s.heights,
            s.scale,
        );
        self.excluded = s
            .excluded
            .chunks_exact(4)
            .map(|a| BoundingBox::from_points(&volume::polygon(&shift(a), s.scale).points, false).polygon())
            .collect();
    }
    pub fn get_shared_printable_polygon(&self) -> Polygon {
        let mut areas = self.volume.extruders.iter().filter(|e| e.shape.len() >= 3);
        let Some(first) = areas.next() else { return self.volume.polygon.clone() };
        let mut p = first.polygon.clone();
        for e in areas {
            let Some(next) = intersection_clipped(std::slice::from_ref(&e.polygon), &[p], Safety::None, self.scale)
                .into_iter()
                .next()
            else {
                return Polygon::default();
            };
            p = next;
        }
        p
    }
    pub fn get_build_volume(&self, shared: bool) -> Box3 {
        let mut b = self.volume.bbox;
        if shared {
            let p = self.get_shared_printable_polygon();
            if !self.volume.extruders.is_empty() && !p.points.is_empty() {
                let bb = BoundingBox::from_points(&p.points, false);
                b.min[0] = self.scale.unscaled(bb.min.x);
                b.min[1] = self.scale.unscaled(bb.min.y);
                b.max[0] = self.scale.unscaled(bb.max.x);
                b.max[1] = self.scale.unscaled(bb.max.y);
            }
        }
        b.min[2] = self.origin[2];
        b.max[2] += self.origin[2];
        b.offset(EPSILON);
        b
    }
    pub(crate) fn excluded_boxes(&self) -> impl Iterator<Item = [[f64; 2]; 2]> + '_ {
        self.excluded.iter().map(|p| {
            let b = BoundingBox::from_points(&p.points, false);
            [b.min, b.max].map(|p| [self.scale.unscaled(p.x), self.scale.unscaled(p.y)])
        })
    }
    pub fn instances(&self) -> impl Iterator<Item = Key> + '_ {
        self.members.iter().copied()
    }
    pub fn contain_instance(&self, k: Key) -> bool {
        self.members.contains(&k)
    }
    pub fn contain_instance_totally(&self, k: Key) -> bool {
        self.contain_instance(k) && !self.outside.contains(&k)
    }
    pub fn intersect_instance(&self, m: &Model, k: Key) -> Result<bool> {
        Ok(self.get_build_volume(false).intersects(bounds(m, k)?))
    }
    pub fn check_outside(&self, m: &Model, k: Key) -> Result<bool> {
        let b = bounds(m, k)?;
        let mut plate = self.get_build_volume(false);
        if b.max[2] > plate.min[2] {
            plate.min[2] += b.min[2]
        }
        let (o, i) = lookup(m, k)?;
        if b.min[2] < f64::from(-0.001f32) {
            return Ok(
                !plate.intersects(b) || self.volume.calc_print_volume_state(o, i)? == PrintVolumeState::PartlyOutside
            );
        }
        if !volume::contains(plate, b) {
            return Ok(true);
        }
        if !self.excluded.is_empty() {
            let hull = o.convex_hull_2d(i.transform, self.scale).map_err(|_| "convex hull merge required")?;
            for p in &self.excluded {
                if !intersection_clipped(std::slice::from_ref(p), std::slice::from_ref(&hull), Safety::None, self.scale)
                    .is_empty()
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
    pub(crate) fn insert(&mut self, m: &Model, k: Key) -> Result<()> {
        let outside = self.check_outside(m, k)?;
        self.members.insert(k);
        if outside {
            self.outside.insert(k);
        } else {
            self.outside.remove(&k);
        }
        Ok(())
    }
    pub fn printable_instance_size(&self, m: &Model) -> usize {
        self.instances()
            .filter(|&k| self.contain_instance_totally(k) && lookup(m, k).is_ok_and(|(_, i)| i.printable))
            .count()
    }
    pub fn has_printable_instances(&self, m: &Model) -> bool {
        self.printable_instance_size(m) > 0
    }
    pub fn get_objects_bounding_box(&self, m: &Model) -> Box3 {
        let mut b = Box3::default();
        for k in self.instances() {
            if let Ok((o, i)) = lookup(m, k) {
                let a = o.instance_bounding_box(i, false);
                if a.defined {
                    b.merge(a.min);
                    b.merge(a.max)
                }
            }
        }
        b
    }
    pub fn translate_all_instance(&self, m: &mut Model, delta: [f64; 3]) {
        for (o, i) in self.instances() {
            if let Some(inst) = m.objects.get_mut(o).and_then(|o| o.instances.get_mut(i)) {
                inst.translate(delta)
            }
        }
    }
    pub fn duplicate_all_instance(&mut self, m: &mut Model, count: usize, skip: &BTreeSet<usize>) -> Result<()> {
        for k in self.members.clone() {
            let (o, i) = lookup(m, k)?;
            if skip.contains(&i.loaded_id.unwrap_or(0)) {
                m.objects[k.0].instances[k.1].printable = false;
                continue;
            }
            let name = o.name.clone();
            for n in 1..=count {
                let mut copy = m.objects[k.0].duplicate();
                copy.name = format!("{name}_{n}");
                copy.backup_id = None;
                self.members.extend((0..copy.instances.len()).map(|j| (m.objects.len(), j)));
                m.objects.push(copy)
            }
        }
        for (o, i) in self.instances() {
            let inst = &mut m.objects[o].instances[i];
            if inst.printable {
                let mut id = inst.id.0;
                while skip.contains(&id) {
                    id += 1
                }
                inst.loaded_id = Some(id)
            }
        }
        Ok(())
    }
    pub fn set_pos_and_size(
        &mut self,
        m: &mut Model,
        origin: [f64; 3],
        size: [f64; 3],
        move_instances: bool,
        clear: bool,
        s: &Shapes,
    ) {
        if move_instances {
            let delta = |j: usize| (origin[j] - self.origin[j] + ((size[j] - self.size[j]) / 2.).trunc()).trunc();
            self.translate_all_instance(m, [delta(0), delta(1), 0.]);
        } else if clear && (self.origin != origin || self.size != size) {
            self.members.clear();
            self.outside.clear()
        }
        self.origin = origin;
        self.size = size;
        self.set_shape(s)
    }
}
