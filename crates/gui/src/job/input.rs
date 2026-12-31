//! What a plate is sliced from. `Print::apply` compares it after every edit, and only a difference makes the
//! result of the plate invalid (`Plater::priv::update_background_process`).
use crate::scene::Scene;
use orca_config::{DynamicConfig, Value};
use orca_model::{ModelObject, ModelVolume, custom_gcode::Info};
use std::sync::Arc;

pub struct Input {
    config: DynamicConfig,
    plate: DynamicConfig,
    /// Only where custom G-code can print it, as in `PartPlate::sync_plate_name_to_print`.
    name: Option<String>,
    size: [f64; 3],
    commands: Info,
    /// With only the copies on this plate, placed relative to it.
    objects: Vec<ModelObject>,
}
/// Settings of all plates by their index.
const BY_PLATE: [&str; 2] = ["wipe_tower_x", "wipe_tower_y"];

/// The settings without what belongs to other plates.
pub(super) fn config_of(scene: &Scene, index: usize) -> DynamicConfig {
    let mut config = scene.config.clone();
    for key in BY_PLATE {
        let own = config.floats(key).and_then(|all| all.get(index)).copied();
        config.insert(key, Value::Floats(own.into_iter().collect()));
    }
    config
}

impl Input {
    pub fn new(scene: &Scene, index: usize) -> Option<Self> {
        let plate = scene.plates.plates.get(index).filter(|_| scene.calibration.is_none())?;
        let config = config_of(scene, index);
        let mut objects: Vec<(usize, ModelObject)> = vec![];
        for (o, i) in plate.instances() {
            let object = &scene.model.objects[o];
            if objects.last().is_none_or(|(last, _)| *last != o) {
                objects.push((o, ModelObject { instances: vec![], ..object.clone() }));
            }
            let mut instance = object.instances[i].clone();
            let place = instance.transform.offset();
            instance.transform.set_offset([0, 1, 2].map(|i| place[i] - plate.origin[i]));
            instance.printable = instance.is_printable(object);
            objects.last_mut().unwrap().1.instances.push(instance);
        }
        let named = |key: &str| {
            let text = config.get(key).filter(|_| key != "filename_format").map(|option| match &option.value {
                Value::String(text) => text.contains("plate_name"),
                Value::Strings(all) => all.iter().any(|text| text.contains("plate_name")),
                _ => false,
            });
            text == Some(true)
        };
        let name = config.keys().any(named).then(|| plate.name.clone());
        Some(Self {
            name,
            config,
            plate: plate.config.clone(),
            size: plate.size,
            commands: scene.model.plates_custom_gcodes.get(&index).cloned().unwrap_or_default(),
            objects: objects.into_iter().map(|(_, object)| object).collect(),
        })
    }
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }
    pub fn same(&self, other: &Self) -> bool {
        same_config(&self.config, &other.config)
            && same_config(&self.plate, &other.plate)
            && self.name == other.name
            && self.size == other.size
            && self.commands == other.commands
            && same_all(&self.objects, &other.objects, same_object)
    }
}
fn same_all<T>(a: &[T], b: &[T], same: impl Fn(&T, &T) -> bool) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
}
fn same_config(a: &DynamicConfig, b: &DynamicConfig) -> bool {
    a.keys().eq(b.keys()) && a.diff(b).is_empty()
}
/// Not the name: a renamed object keeps its result.
fn same_object(a: &ModelObject, b: &ModelObject) -> bool {
    same_config(&a.config, &b.config)
        && a.layer_height_profile.get() == b.layer_height_profile.get()
        && a.layer_config_ranges.iter().len() == b.layer_config_ranges.iter().len()
        && a.layer_config_ranges
            .iter()
            .zip(b.layer_config_ranges.iter())
            .all(|(a, b)| a.0 == b.0 && same_config(&a.1, &b.1))
        && a.brim_points == b.brim_points
        && same_all(&a.instances, &b.instances, |a, b| a.transform == b.transform && a.printable == b.printable)
        && same_all(&a.volumes, &b.volumes, same_volume)
}
fn same_volume(a: &ModelVolume, b: &ModelVolume) -> bool {
    a.kind == b.kind
        && a.transform == b.transform
        && (Arc::ptr_eq(&a.mesh, &b.mesh) || a.mesh == b.mesh)
        && same_config(&a.config, &b.config)
        && a.supported_facets == b.supported_facets
        && a.seam_facets == b.seam_facets
        && a.mmu_segmentation_facets == b.mmu_segmentation_facets
        && a.fuzzy_skin_facets == b.fuzzy_skin_facets
        && a.texture_displacement_facets == b.texture_displacement_facets
        && match (&a.displacement, &b.displacement) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
}

/// The names of all plates and whether they are locked, which the archive of a slice holds too.
pub type Labels = Vec<(String, bool)>;
pub fn labels(scene: &Scene) -> Labels {
    scene.plates.plates.iter().map(|plate| (plate.name.clone(), plate.locked)).collect()
}
/// Every plate with something to print has its G-code.
pub fn complete(scene: &Scene, out: &super::Output) -> bool {
    let mut used = (0..).zip(&scene.plates.plates).filter(|(_, p)| p.instances().next().is_some());
    used.all(|(plate, _)| out.contains(plate))
}

impl crate::App {
    /// After an edit, the plates that it doesn't touch keep their results and a running job goes on.
    pub fn keep_results(&mut self) {
        self.history.note(&self.editor);
        let revision = self.editor.revision;
        let scene = &self.editor.scene;
        let now = |plate: usize| Input::new(scene, plate - 1);
        let same = |old: Option<&Input>, plate| old.zip(now(plate)).is_some_and(|(old, new)| old.same(&new));
        let mut towers = vec![];
        if let Some(((sliced, _), out)) = self.output.as_mut().filter(|(at, _)| at.0 != revision) {
            for plate in out.finished() {
                if !same(out.inputs.get(&plate), plate) {
                    out.invalidate_plate(plate - 1);
                }
            }
            out.all &= complete(scene, out);
            if let Err(e) = out.relabel(labels(scene)) {
                self.message = e;
            }
            self.preview.keep(out, *sliced, revision);
            if out.contains(scene.current) {
                self.notices.keep(*sliced, revision);
            }
            towers.clone_from(&out.towers);
            *sliced = revision;
        }
        if let Some(job) = self.job.as_mut().filter(|job| job.revision.0 != revision)
            && !job.inputs.is_empty()
            && job.inputs.iter().all(|(&plate, input)| same(Some(input), plate))
        {
            self.notices.keep(job.revision.0, revision);
            job.revision.0 = revision;
        }
        if !towers.is_empty() {
            self.editor.scene.show_real_towers(&towers);
            self.view = None;
        }
    }
}
