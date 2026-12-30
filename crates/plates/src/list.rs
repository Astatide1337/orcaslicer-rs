//! PartPlateList in slic3r/GUI/PartPlate.cpp.
use super::*;
use orca_config::{DynamicConfig, Value};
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
    /// Moves a plate to `new`, shifting the plates in between by one. Membership is rebuilt first; the
    /// instances, per-plate custom G-codes and prime tower positions in `project` then follow their plate.
    /// The caller makes `new` the current plate.
    pub fn move_plate_to_index(
        &mut self,
        m: &mut Model,
        project: &mut DynamicConfig,
        old: usize,
        new: usize,
    ) -> Result<()> {
        let count = self.plates.len();
        if old == new || old >= count || new >= count {
            return Err("cannot move plate".into());
        }
        self.reload_all_objects(m)?;
        for key in ["wipe_tower_x", "wipe_tower_y"] {
            if let Some(Value::Floats(places)) = project.get_mut(key).map(|o| &mut o.value)
                && let Some(&first) = places.first()
            {
                places.resize(places.len().max(count), first);
                let moved = places.remove(old);
                places.insert(new, moved);
            }
        }
        let plate = self.plates.remove(old);
        self.plates.insert(new, plate);
        m.plates_custom_gcodes = std::mem::take(&mut m.plates_custom_gcodes)
            .into_iter()
            .map(|(i, codes)| {
                let to = match i {
                    _ if i == old => new,
                    _ if old < i && i <= new => i - 1,
                    _ if new <= i && i < old => i + 1,
                    _ => i,
                };
                (to, codes)
            })
            .collect();
        self.position(m, true);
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

#[cfg(test)]
mod tests {
    use super::*;
    use orca_geometry::Transformation;
    use orca_model::{ModelVolumeType, custom_gcode};

    fn check(old: usize, new: usize, order: [usize; 5], x: [f64; 5], y: [f64; 5], codes: [usize; 4]) {
        let bed = vec![[0., 0.], [200., 0.], [200., 200.], [0., 200.]];
        let mut list = PartPlateList::new([200., 200., 240.], Shapes { bed, ..Default::default() });
        let mut m = Model::default();
        for _ in 1..5 {
            list.create_plate(&mut m, false).unwrap();
        }
        let origins: Vec<_> = list.plates.iter().map(|p| p.origin).collect();
        for (j, origin) in origins.iter().enumerate() {
            let obj = m.add_object();
            obj.add_volume(orca_mesh::its_make_cube(10., 10., 10.), ModelVolumeType::ModelPart);
            obj.add_instance(Transformation::default());
            // The cube on the last plate hangs over its edge.
            let inset = if j == 4 { 195. } else { 20. };
            obj.instances[0].transform.set_offset([origin[0] + inset, origin[1] + 20., 0.]);
            list.plates[j].name = j.to_string();
            list.plates[j].locked = j == old;
            list.plates[j].metadata.insert("tag".into(), j.to_string());
        }
        let ids: Vec<_> = m.objects.iter().map(|o| o.instances[0].id.0).collect();
        // The mode marks which entry is which; 9 belongs to no plate.
        use custom_gcode::Mode::{MultiAsSingle, MultiExtruder, SingleExtruder};
        let info = |mode| custom_gcode::Info { mode, gcodes: vec![] };
        let marks = [SingleExtruder, MultiAsSingle, MultiExtruder, MultiAsSingle];
        for (i, mode) in [old, new, 2, 9].into_iter().zip(marks) {
            m.plates_custom_gcodes.insert(i, info(mode));
        }
        let mut project = DynamicConfig::default();
        // A short list is filled with its first value before the move.
        project.set("wipe_tower_x", Value::Floats(vec![10., 11.])).unwrap();
        project.set("wipe_tower_y", Value::Floats(vec![20., 21., 22., 23., 24.])).unwrap();

        // Membership is stale here: the move has to rebuild it.
        list.move_plate_to_index(&mut m, &mut project, old, new).unwrap();

        for (at, &was) in order.iter().enumerate() {
            let p = &list.plates[at];
            assert_eq!((p.index, p.origin), (at, origins[at]));
            assert_eq!((p.name.as_str(), p.metadata["tag"].as_str()), (&*was.to_string(), &*was.to_string()));
            assert_eq!(p.locked, was == old);
            assert_eq!(p.instances().collect::<Vec<_>>(), [(was, 0)]);
            assert_eq!(p.contain_instance_totally((was, 0)), was != 4);
            let inset = if was == 4 { 195. } else { 20. };
            let expected = [origins[at][0] + inset, origins[at][1] + 20., 0.];
            assert_eq!(m.objects[was].instances[0].transform.offset(), expected);
            assert_eq!(m.objects[was].instances[0].id.0, ids[was]);
        }
        assert_eq!(project.floats("wipe_tower_x").unwrap(), x);
        assert_eq!(project.floats("wipe_tower_y").unwrap(), y);
        let got: Vec<_> = m.plates_custom_gcodes.iter().map(|(&i, c)| (i, c.mode)).collect();
        let mut expected: Vec<_> = codes.into_iter().zip(marks).collect();
        expected.sort_by_key(|e| e.0);
        assert_eq!(got, expected);
    }

    #[test]
    fn a_plate_moved_later_takes_its_contents_along() {
        check(1, 3, [0, 2, 3, 1, 4], [10., 10., 10., 11., 10.], [20., 22., 23., 21., 24.], [3, 2, 1, 9]);
    }

    #[test]
    fn a_plate_moved_earlier_takes_its_contents_along() {
        check(3, 1, [0, 3, 1, 2, 4], [10., 10., 11., 10., 10.], [20., 23., 21., 22., 24.], [1, 2, 3, 9]);
    }
}
