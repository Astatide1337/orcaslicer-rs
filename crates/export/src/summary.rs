//! What a project file tells about the filaments and the first layer of a plate.
use crate::plate::Plate;
use crate::tools::ToolOrdering;
use orca_slicer::print::Print;
use std::collections::BTreeSet;

/// Which filaments print which layers.
#[derive(Debug, Default)]
pub struct FilamentUse {
    /// The filaments of every printed layer in their order.
    layers: Vec<Vec<u32>>,
    /// The mixed filaments that some layer needs.
    pub mixed: BTreeSet<usize>,
}
impl FilamentUse {
    pub(crate) fn add(&mut self, order: &ToolOrdering) {
        self.mixed.extend(order.used_mixed.iter().map(|&id| id as usize));
        self.layers.extend(order.layers.iter().map(|l| l.extruders.clone()));
    }

    pub(crate) fn used(&self) -> BTreeSet<usize> {
        self.layers.iter().flatten().map(|&id| id as usize).collect()
    }

    /// Each set of filaments with the ranges of layers that use it, as the hash table of the original orders them.
    pub fn ranges(&self) -> Vec<(Vec<u32>, Vec<[usize; 2]>)> {
        let mut table = HashTable::default();
        for (i, layer) in self.layers.iter().enumerate() {
            let mut set = layer.clone();
            set.sort_unstable();
            let ranges = table.entry(set);
            match ranges.last_mut() {
                Some(last) if last[1] + 1 == i => last[1] = i,
                _ => ranges.push([i, i]),
            }
        }
        table.0
    }

    /// The filament and its nozzle after each change.
    pub fn changes(&self, map: &[i32]) -> Vec<[u32; 2]> {
        let nozzle = |f: u32| map.get(f as usize).filter(|m| **m > 0).map_or(0, |m| *m as u32 - 1);
        let mut out: Vec<_> = self.layers.iter().flatten().map(|f| [*f, nozzle(*f)]).collect();
        out.dedup();
        out
    }
}

/// `std::unordered_map` of libstdc++ with `FilamentSequenceHash`, for the order of its elements.
#[derive(Default)]
struct HashTable(Vec<(Vec<u32>, Vec<[usize; 2]>)>);
impl HashTable {
    /// How many buckets the table grows through.
    const BUCKETS: [u64; 14] = [13, 29, 59, 127, 257, 541, 1109, 2357, 5087, 10273, 20753, 42043, 85229, 172_933];

    fn buckets(elements: usize) -> u64 {
        *Self::BUCKETS.iter().find(|b| elements as u64 <= **b).unwrap_or(&Self::BUCKETS[13])
    }
    fn bucket(key: &[u32], buckets: u64) -> u64 {
        key.iter().fold(0, |hash, f| hash | 1u64.wrapping_shl(*f)) % buckets
    }
    /// A bucket's elements are neighbors. A new one goes in front of them, or of everything if there are none.
    fn insert(&mut self, element: (Vec<u32>, Vec<[usize; 2]>), buckets: u64) {
        let own = Self::bucket(&element.0, buckets);
        let place = self.0.iter().position(|e| Self::bucket(&e.0, buckets) == own).unwrap_or(0);
        self.0.insert(place, element);
    }
    fn entry(&mut self, key: Vec<u32>) -> &mut Vec<[usize; 2]> {
        if !self.0.iter().any(|e| e.0 == key) {
            let buckets = Self::buckets(self.0.len() + 1);
            if buckets != Self::buckets(self.0.len()) {
                std::mem::take(&mut self.0).into_iter().for_each(|e| self.insert(e, buckets));
            }
            self.insert((key.clone(), vec![]), buckets);
        }
        let found = self.0.iter_mut().find(|e| e.0 == key);
        &mut found.expect("it has just been inserted").1
    }
}

/// The first layer of an object, or the prime tower.
#[derive(Debug, Clone, Default)]
pub struct Footprint {
    pub name: String,
    /// Left, front, right and back, in millimeters from the corner of the plate.
    pub bounds: [f64; 4],
    pub area: f32,
    pub layer_height: f32,
}

/// `PrintObject::get_first_layer_bbox` for every object.
pub fn footprints(print: &Print, plate: &Plate) -> Vec<Footprint> {
    let scale = print.settings.scale;
    let factor = scale.unscaled(1);
    let of = |(o, bounds): (&orca_slicer::print::PrintObject, &orca_geometry::BoundingBox)| {
        let layer = &o.layers[0];
        let area = layer.lslices.iter().fold(0f32, |sum, slice| (f64::from(sum) + slice.area()) as f32);
        let [min, max] = if bounds.defined { [bounds.min, bounds.max] } else { Default::default() };
        Footprint {
            name: o.model.name.clone(),
            bounds: [min.x, min.y, max.x, max.y].map(|v| scale.unscaled(v)),
            area: (f64::from(area) * (factor * factor)) as f32,
            layer_height: layer.height as f32,
        }
    };
    print.objects.iter().zip(&plate.first_layer_boxes).map(of).collect()
}

/// The prime tower as two of its corners.
pub fn tower_footprint(print: &Print, plate: &Plate) -> Option<[f64; 4]> {
    let corners = plate.tower_corners(print);
    let at = |i: usize| -> Option<[f64; 2]> {
        let p = corners.get(i)?;
        let scale = print.settings.scale;
        let [x, y, _] = print.settings.origin;
        Some([scale.unscaled(p.x) - x, scale.unscaled(p.y) - y])
    };
    let (a, b) = (at(0)?, at(2)?);
    Some([a[0], a[1], b[0], b[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORDER_IN: &[&[u32]] = &[
        &[1, 3],
        &[1, 4],
        &[0, 1, 2, 3, 6],
        &[0, 1, 2, 6],
        &[1, 2, 5],
        &[0],
        &[0],
        &[1],
        &[4, 5],
        &[4, 5, 6],
        &[4, 6],
        &[2, 5, 6],
        &[3, 4],
        &[1, 4, 5],
        &[2, 3],
        &[0, 2, 3],
        &[1],
        &[0, 4],
        &[0, 2, 6],
        &[0, 3],
        &[3],
        &[4, 5],
        &[4, 5],
        &[2, 5, 6],
        &[2, 3, 4],
        &[0, 3],
        &[0, 1, 6],
        &[4, 5, 6],
        &[0, 2, 3],
        &[3, 4],
        &[0, 1, 2, 3],
        &[1, 2, 3, 4],
        &[0, 5],
        &[4],
        &[1, 2, 4, 5, 6],
        &[4, 6],
        &[2, 5, 6],
        &[4],
        &[2],
        &[1, 5],
        &[1],
        &[1, 2, 5],
        &[0, 2, 3, 6],
        &[0, 1],
        &[0, 3, 4, 5, 6],
        &[0, 2, 5, 6],
        &[5],
        &[2, 3, 4, 5, 6],
    ];
    const ORDER_OUT: &[&[u32]] = &[
        &[2, 3, 4, 5, 6],
        &[5],
        &[0, 2, 5, 6],
        &[0, 3, 4, 5, 6],
        &[0, 1],
        &[1, 4, 5],
        &[0, 1, 2, 3, 6],
        &[3, 4],
        &[4, 5, 6],
        &[2, 5, 6],
        &[0, 2, 3],
        &[4, 5],
        &[4, 6],
        &[1],
        &[1, 2, 4, 5, 6],
        &[1, 2, 5],
        &[0, 3],
        &[0],
        &[1, 2, 3, 4],
        &[0, 2, 3, 6],
        &[1, 4],
        &[0, 1, 2, 6],
        &[2, 3],
        &[0, 4],
        &[1, 3],
        &[0, 2, 6],
        &[0, 1, 6],
        &[3],
        &[2, 3, 4],
        &[0, 1, 2, 3],
        &[0, 5],
        &[2],
        &[4],
        &[1, 5],
    ];

    #[test]
    fn sets_of_filaments_come_in_the_order_of_the_hash_table() {
        // std::unordered_map gave this order for the same insertions.
        let used = FilamentUse { layers: ORDER_IN.iter().map(|l| l.to_vec()).collect(), ..Default::default() };
        let found: Vec<_> = used.ranges().into_iter().map(|r| r.0).collect();
        assert_eq!(found, ORDER_OUT.iter().map(|l| l.to_vec()).collect::<Vec<_>>());
    }
}
