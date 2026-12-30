//! PartPlateList in slic3r/GUI/PartPlate.cpp.
use super::*;
use orca_project::Plate;
use std::collections::BTreeSet;

pub const MAX_PLATES: usize = 36;
#[derive(Clone)]
pub struct PartPlateList {
    pub plates: Vec<PartPlate>,
    pub unprintable: BTreeSet<Key>,
    pub size: [f64; 3],
    pub shapes: Shapes,
}
impl PartPlateList {
    pub fn new(size: [f64; 3], shapes: Shapes) -> Self {
        let plate = PartPlate::new(0, [0.; 3], size, &shapes);
        Self { plates: vec![plate], unprintable: Default::default(), size, shapes }
    }
    pub fn columns(&self) -> usize {
        (self.plates.len() as f32).sqrt().ceil() as usize
    }
    pub fn plate_stride_x(&self) -> f64 {
        self.size[0] * 1.2
    }
    pub fn plate_stride_y(&self) -> f64 {
        self.size[1] * 1.2
    }
    pub fn compute_shape_position(&self, i: usize, cols: usize) -> [f64; 2] {
        [(i % cols) as f64 * self.plate_stride_x(), (-((i / cols) as i32) as f64) * self.plate_stride_y()]
    }
    pub fn compute_origin(&self, i: usize, cols: usize) -> [f64; 3] {
        let [x, y] = self.compute_shape_position(i, cols);
        [x, y, 0.]
    }
    pub fn compute_origin_using_new_size(&self, i: usize, w: i32, d: i32) -> [f64; 3] {
        let c = self.columns();
        [(i % c) as f64 * (w as f64 * 1.2), (-((i / c) as i32) as f64) * (d as f64 * 1.2), 0.]
    }
    pub fn compute_origin_for_unprintable(&self) -> [f64; 3] {
        let c = self.columns();
        let n = self.plates.len();
        if n == c * c { self.compute_origin(n + c - 1, c + 1) } else { self.compute_origin(n, c) }
    }
    fn position(&mut self, m: &mut Model, moving: bool) {
        for i in 0..self.plates.len() {
            let origin = self.compute_origin(i, self.columns());
            self.plates[i].index = i;
            self.plates[i].set_pos_and_size(m, origin, self.size, moving, false, &self.shapes)
        }
    }
    pub fn reset_size(&mut self, m: &mut Model, size: [f64; 3], reload: bool) -> Result<()> {
        if size != self.size {
            self.size = size;
            self.position(m, false);
            self.clear();
            if reload {
                self.reload_all_objects(m)?
            }
        }
        Ok(())
    }
    pub fn set_shapes(&mut self, s: Shapes) {
        for p in &mut self.plates {
            p.set_shape(&s)
        }
        self.shapes = s
    }
    pub fn create_plate(&mut self, m: &mut Model, moving: bool) -> Result<usize> {
        let i = self.plates.len();
        if i >= MAX_PLATES {
            return Err("plate limit exceeded".into());
        }
        if moving && i == self.columns().pow(2) {
            self.reload_all_objects(m)?
        }
        self.plates.push(PartPlate::new(i, [0.; 3], self.size, &self.shapes));
        self.position(m, moving);
        if moving {
            self.construct_objects_list_for_new_plate(m, i)?;
        }
        Ok(i)
    }
    pub fn delete_plate(&mut self, m: &mut Model, i: usize) -> Result<()> {
        if self.plates.len() == 1 || i >= self.plates.len() {
            return Err("cannot remove plate".into());
        }
        let old = self.compute_origin_for_unprintable();
        let mut removed = self.plates.remove(i);
        let origin = self.compute_origin_for_unprintable();
        removed.set_pos_and_size(m, origin, self.size, true, false, &self.shapes);
        for &(o, j) in &self.unprintable {
            if let Some(inst) = m.objects.get_mut(o).and_then(|obj| obj.instances.get_mut(j)) {
                inst.translate([(origin[0] - old[0]).trunc(), (origin[1] - old[1]).trunc(), 0.]);
            }
        }
        m.plates_custom_gcodes = std::mem::take(&mut m.plates_custom_gcodes)
            .into_iter()
            .filter(|(k, _)| *k != i)
            .map(|(k, v)| (if k > i { k - 1 } else { k }, v))
            .collect();
        self.position(m, true);
        let last = self.plates.last_mut().unwrap();
        for k in removed.instances() {
            if last.intersect_instance(m, k)? {
                last.insert(m, k)?
            } else {
                self.unprintable.insert(k);
            }
        }
        Ok(())
    }
    pub fn find_instance_bbox(&self, bb: Box3) -> Option<usize> {
        self.plates.iter().position(|p| {
            let mut b = p.volume.bbox;
            b.offset(BED_EPSILON);
            b.min[2] = -1e10;
            b.max[2] = 1e3;
            b.intersects(bb)
        })
    }
    pub fn find_instance(&self, k: Key) -> Option<usize> {
        self.plates.iter().position(|p| p.contain_instance(k))
    }
    pub fn find_instance_totally(&self, k: Key) -> Option<usize> {
        self.plates.iter().position(|p| p.contain_instance_totally(k))
    }
    fn remove(&mut self, k: Key) {
        self.unprintable.remove(&k);
        for p in &mut self.plates {
            p.members.remove(&k);
            p.outside.remove(&k);
        }
    }
    pub fn notify_instance_update(&mut self, m: &Model, k: Key) -> Result<Option<usize>> {
        self.assign(m, k, true)
    }
    fn assign(&mut self, m: &Model, k: Key, notify: bool) -> Result<Option<usize>> {
        let b = bounds(m, k)?;
        if notify && self.unprintable.contains(&k) {
            let pos = self.compute_origin_for_unprintable();
            if pos[0] <= b.min[0] && pos[1] >= b.min[1] {
                return Ok(None);
            }
        }
        let owner = self
            .find_instance(k)
            .filter(|&i| self.plates[i].get_build_volume(false).intersects(b))
            .or_else(|| self.plates.iter().position(|p| p.get_build_volume(false).intersects(b)));
        if notify
            && let Some(i) = owner
            && !self.plates[i].contain_instance(k)
            && self.plates[i].config.bool("spiral_mode") == Some(true)
        {
            return Err("changing spiral-mode object settings requires the GUI preset context".into());
        }
        self.remove(k);
        if let Some(i) = owner {
            self.plates[i].insert(m, k)?
        } else {
            let o = self.compute_origin_for_unprintable();
            if o[0] <= b.min[0] && o[1] >= b.min[1] {
                self.unprintable.insert(k);
            }
        }
        Ok(owner)
    }
    pub fn add_to_plate(&mut self, m: &mut Model, k: Key, id: usize) -> Result<()> {
        let mut center = self.plates.get(id).ok_or("invalid plate")?.volume.bbox.center();
        if self.find_instance(k) == Some(id) {
            return Ok(());
        }
        center[2] = lookup(m, k)?.1.transform.offset()[2];
        m.objects[k.0].instances[k.1].transform.set_offset(center);
        self.remove(k);
        self.plates[id].insert(m, k)
    }
    fn clear(&mut self) {
        self.unprintable.clear();
        for p in &mut self.plates {
            p.members.clear();
            p.outside.clear()
        }
    }
    pub fn reload_all_objects(&mut self, m: &Model) -> Result<()> {
        self.clear();
        for k in keys(m) {
            self.assign(m, k, false)?;
        }
        Ok(())
    }
    pub fn construct_objects_list_for_new_plate(&mut self, m: &Model, i: usize) -> Result<()> {
        if i >= self.plates.len() {
            return Err("invalid plate".into());
        }
        self.unprintable.clear();
        let pos = self.compute_origin_for_unprintable();
        for k in keys(m) {
            if self.plates[..i].iter().any(|p| p.contain_instance(k)) {
                continue;
            }
            let b = bounds(m, k)?;
            if self.plates[i].get_build_volume(false).intersects(b) {
                self.plates[i].insert(m, k)?
            } else if pos[0] <= b.min[0] && pos[1] >= b.min[1] {
                self.unprintable.insert(k);
            }
        }
        Ok(())
    }
    pub fn rebuild_plates_after_arrangement(&mut self, m: &mut Model, order: &[usize], recycle: bool) -> Result<()> {
        if order.len() != m.objects.len() {
            return Err("missing arrangement order".into());
        }
        let mut indices = (0..order.len()).collect::<Vec<_>>();
        orca_geometry::libstdcxx_sort::sort(&mut indices, |i| order[*i]);
        let mut objects = std::mem::take(&mut m.objects).into_iter().map(Some).collect::<Vec<_>>();
        m.objects = indices.into_iter().map(|i| objects[i].take().unwrap()).collect();
        self.reload_all_objects(m)?;
        if recycle {
            for i in (1..self.plates.len()).rev() {
                let p = &self.plates[i];
                if !p.has_printable_instances(m) {
                    self.delete_plate(m, i)?
                } else if !p.locked {
                    break;
                }
            }
        }
        Ok(())
    }
    /// On disk, old or absent grouping modes leave the new plate's Auto For Flush default intact.
    pub fn load_project_plates(&mut self, m: &Model, data: &[Plate]) -> Result<()> {
        self.restore_plates(m, data, true)
    }

    /// In a live settings snapshot an absent mode means Same as Global.
    pub fn load_from_3mf_structure(&mut self, m: &Model, data: &[Plate]) -> Result<()> {
        self.restore_plates(m, data, false)
    }

    fn restore_plates(&mut self, m: &Model, data: &[Plate], from_file: bool) -> Result<()> {
        if data.len() > MAX_PLATES {
            return Err("plate limit exceeded".into());
        }
        if data.is_empty() {
            return Err("no plates".into());
        }
        let cols = (data.len() as f32).sqrt().ceil() as usize;
        let mut plates = vec![];
        for (i, d) in data.iter().enumerate() {
            let mut p = PartPlate::new(i, self.compute_origin(i, cols), self.size, &self.shapes);
            if !from_file {
                p.config.remove("filament_map_mode");
            }
            p.load_settings(&d.settings)?;
            plates.push(p);
        }
        self.plates = plates;
        self.reload_all_objects(m)
    }
    pub fn store_to_3mf_structure(&self) -> Result<Vec<Plate>> {
        self.plates
            .iter()
            .map(|p| {
                Ok(Plate {
                    settings: p.store_settings()?,
                    objects_and_instances: p.instances().collect(),
                    ..Plate::default()
                })
            })
            .collect()
    }
}
fn keys(m: &Model) -> impl Iterator<Item = Key> + '_ {
    m.objects.iter().enumerate().flat_map(|(o, obj)| (0..obj.instances.len()).map(move |i| (o, i)))
}
