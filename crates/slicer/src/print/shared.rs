//! Equal objects are sliced once and share the result.
use super::{Print, PrintObject};
use orca_config::DynamicConfig;
use orca_model::ModelVolume;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// A list that several objects may share. Changing it copies it first if another object still uses it.
#[derive(Clone, Debug)]
pub struct Shared<T>(Arc<Vec<T>>);

impl<T> Default for Shared<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}
impl<T> From<Vec<T>> for Shared<T> {
    fn from(list: Vec<T>) -> Self {
        Self(Arc::new(list))
    }
}
impl<T> Deref for Shared<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}
impl<T: Clone> DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        Arc::make_mut(&mut self.0)
    }
}
impl<'a, T> IntoIterator for &'a Shared<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl<'a, T: Clone> IntoIterator for &'a mut Shared<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        Arc::make_mut(&mut self.0).iter_mut()
    }
}

fn same_config(a: &DynamicConfig, b: &DynamicConfig) -> bool {
    a.keys().eq(b.keys()) && a.iter().zip(b.iter()).all(|(a, b)| a.1.equals(b.1).unwrap_or(false))
}
fn same_volume(a: &ModelVolume, b: &ModelVolume) -> bool {
    a.kind == b.kind
        && Arc::ptr_eq(&a.mesh, &b.mesh)
        && a.transform == b.transform
        && a.supported_facets == b.supported_facets
        && a.seam_facets == b.seam_facets
        && a.mmu_segmentation_facets == b.mmu_segmentation_facets
        && a.fuzzy_skin_facets == b.fuzzy_skin_facets
        && same_config(&a.config, &b.config)
}

impl PrintObject {
    /// Whether slicing both gives the same layers. Meshes have to be the same in memory, as they are for clones.
    fn slices_like(&self, other: &Self) -> bool {
        let (a, b) = (&self.model, &other.model);
        let (ranges_a, ranges_b) = (a.layer_config_ranges.iter(), b.layer_config_ranges.iter());
        self.trafo.matrix == other.trafo.matrix
            && self.center_offset == other.center_offset
            && a.volumes.len() == b.volumes.len()
            && a.volumes.iter().zip(&b.volumes).all(|(a, b)| same_volume(a, b))
            && a.layer_height_profile.get() == b.layer_height_profile.get()
            && same_config(&a.config, &b.config)
            && a.layer_config_ranges.iter().count() == b.layer_config_ranges.iter().count()
            && ranges_a.zip(ranges_b).all(|(a, b)| a.0 == b.0 && same_config(&a.1, &b.1))
    }
}

impl Print {
    /// Finds the objects that need no slicing of their own. Belts give each object other heights.
    pub fn find_shared_objects(&mut self) {
        for i in 0..self.objects.len() {
            let own = |j: &usize| self.objects[*j].shared.is_none() && self.objects[i].slices_like(&self.objects[*j]);
            self.objects[i].shared = if self.settings.config.belt_printer { None } else { (0..i).find(own) };
        }
    }

    /// Gives these objects the layers of the equal ones.
    pub fn share_layers(&mut self) {
        for i in 0..self.objects.len() {
            let Some(first) = self.objects[i].shared else { continue };
            let [first, own] = self.objects.get_disjoint_mut([first, i]).expect("an object shares with an earlier one");
            own.layers = first.layers.clone();
            own.support_layers = first.support_layers.clone();
            own.first_layer_slices.clone_from(&first.first_layer_slices);
            own.first_layer_groups.clone_from(&first.first_layer_groups);
        }
    }
}
