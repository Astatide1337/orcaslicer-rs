//! ModelObject::split and ModelObject::convert_units.
use crate::{Model, ModelObject, ModelVolume, ObjectId, Source, Vec3d};
use orca_config::ConfigError;
use orca_mesh::TriangleMesh;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConversionType {
    ToInch,
    FromInch,
    ToMeter,
    FromMeter,
}
impl ConversionType {
    fn factor(self) -> f32 {
        match self {
            Self::ToInch => 1. / 25.4_f32,
            Self::FromInch => 25.4,
            Self::ToMeter => 0.001,
            Self::FromMeter => 1000.,
        }
    }
}
impl ModelObject {
    pub fn convert_units(&self, conversion: ConversionType, selected: &[usize], object_idx: usize) -> Self {
        let mut object = self.clone();
        object.id = ObjectId::allocate(3);
        object.layer_height_profile.id = ObjectId(object.id.0 + 2);
        for i in &mut object.instances {
            i.id = ObjectId::allocate(1)
        }
        object.brim_points.clear();
        object.volumes.clear();
        object.input_file.clear();
        for (index, src) in self.volumes.iter().enumerate() {
            if src.mesh.indices().is_empty() {
                continue;
            }
            let mut v = ModelVolume::new((*src.mesh).clone(), src.kind);
            v.name.clone_from(&src.name);
            v.config.clone_from(&src.config);
            v.material_id.clone_from(&src.material_id);
            v.source = Source {
                mesh_offset: v.source.mesh_offset,
                object_idx: Some(object_idx),
                volume_idx: Some(index),
                ..src.source.clone()
            };
            v.copy_paint(src);
            let mut offset = src.transform.offset();
            if selected.is_empty() || selected.contains(&index) {
                let factor = conversion.factor();
                let mut mesh = TriangleMesh::new((*v.mesh).clone());
                mesh.scale([factor; 3]);
                v.mesh = Arc::new(mesh.its().clone());
                v.loaded_stats = None;
                offset = offset.map(|x| factor as f64 * x);
                match conversion {
                    ConversionType::ToInch | ConversionType::FromInch => {
                        v.source.from_inches = conversion == ConversionType::FromInch
                    }
                    ConversionType::ToMeter | ConversionType::FromMeter => {
                        v.source.from_meters = conversion == ConversionType::FromMeter
                    }
                }
            }
            v.transform.set_offset(offset);
            object.volumes.push(v);
        }
        object
    }

    pub fn split(&self) -> Result<Vec<Self>, ConfigError> {
        self.split_with_paint(false)
    }
    pub fn split_with_paint(&self, remap: bool) -> Result<Vec<Self>, ConfigError> {
        let multi = self.volumes.len() > 1;
        let mut objects = vec![];
        for src in self.volumes.iter().filter(|v| v.is_model_part()) {
            let mut parts = if multi { vec![(*src.mesh).clone()] } else { src.mesh.split() };
            parts.retain(|m| m.indices().len() >= 3);
            let count = parts.len();
            for (index, mut part) in parts.into_iter().enumerate() {
                if !multi && part.volume() < 0. {
                    part.flip_triangles();
                }
                let mut obj = Self {
                    name: if count == 1 { src.name.clone() } else { format!("{}_{}", self.name, index + 1) },
                    config: self.config.clone(),
                    ..Default::default()
                };
                obj.config.apply(&src.config, true)?;
                for inst in &self.instances {
                    obj.add_instance(inst.transform).printable = inst.printable;
                }
                let mut v = ModelVolume::new(part, src.kind);
                v.name.clone_from(&src.name);
                v.emboss_shape.clone_from(&src.emboss_shape);
                v.material_id.clone_from(&src.material_id);
                if multi {
                    v.copy_paint(src);
                } else if remap {
                    v.remap_from(src);
                }
                let a = v.transform.offset();
                let b = src.transform.offset();
                let shift = std::array::from_fn(|i| a[i] + b[i]);
                v.transform = src.transform;
                v.transform.set_offset([0.; 3]);
                v.source = Source::default();
                for inst in &mut obj.instances {
                    let delta = inst.transform_vector(shift, true);
                    let old = inst.transform.offset();
                    inst.transform.set_offset(std::array::from_fn(|i| old[i] + delta[i]));
                }
                obj.volumes.push(v);
                objects.push(obj);
            }
        }
        Ok(objects)
    }
}

/// Where the part that replaces another one stands.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Standing {
    /// The points of the new file stay where those of the old file were.
    File,
    /// The middle stays where it was.
    Middle,
}

impl ModelObject {
    /// `replace_volume_with_stl` and `reload_from_disk`: the new part takes over the kind, settings and place of the old
    /// one and is converted like it. `remap` moves the painting to the new surface. Without it, a part that keeps its
    /// place in the file keeps the painting of the triangles with the same number.
    pub fn replace_volume(&mut self, index: usize, mut new: ModelVolume, standing: Standing, remap: bool) {
        const SINKING: f64 = -0.001;
        let sinking = self.min_max_z().is_some_and(|[min, _]| min < SINKING);
        let old = &self.volumes[index];
        let shift = new.source.mesh_offset;
        new.id = ObjectId::allocate(14);
        // Both are settings of a volume, which always fit each other.
        let _ = new.config.apply(&old.config, true);
        new.kind = old.kind;
        new.material_id.clone_from(&old.material_id);
        new.transform = old.transform;
        if standing == Standing::File {
            let moved: Vec3d = std::array::from_fn(|i| shift[i] - old.source.mesh_offset[i]);
            let m = old.transform.matrix;
            new.translate(std::array::from_fn(|i| (0..3).map(|j| m[i][j] * moved[j]).sum()));
        } else {
            new.source.mesh_offset = old.source.mesh_offset;
            new.source.object_idx = old.source.object_idx;
            new.source.volume_idx = old.source.volume_idx;
        }
        let factor = match (old.source.from_inches, old.source.from_meters) {
            (true, _) => Some(ConversionType::FromInch.factor()),
            (_, true) => Some(ConversionType::FromMeter.factor()),
            _ => None,
        };
        if let Some(factor) = factor {
            let mut mesh = TriangleMesh::new((*new.mesh).clone());
            mesh.scale([factor; 3]);
            new.mesh = Arc::new(mesh.its().clone());
            new.loaded_stats = None;
            new.transform.set_offset([0.; 3]);
            new.source.from_inches = old.source.from_inches;
            new.source.from_meters = !old.source.from_inches;
        }
        if remap {
            let channels =
                [&old.supported_facets, &old.seam_facets, &old.mmu_segmentation_facets, &old.fuzzy_skin_facets];
            if channels.iter().any(|c| !c.is_empty()) {
                let mut from = old.clone();
                let mut mesh = (*from.mesh).clone();
                mesh.translate(shift.map(|v| v as f32));
                from.mesh = Arc::new(mesh);
                new.remap_shifted(&from, shift);
            }
        } else if standing == Standing::File {
            new.copy_paint(old);
        }
        self.volumes[index] = new;
        if !sinking {
            self.ensure_on_bed(false);
        }
    }
    /// `scale_mesh_after_creation`: the parts and their places, not the instances.
    pub fn scale_meshes(&mut self, factor: f32) {
        for v in &mut self.volumes {
            let mut mesh = TriangleMesh::new((*v.mesh).clone());
            mesh.scale([factor; 3]);
            v.mesh = Arc::new(mesh.its().clone());
            v.loaded_stats = None;
            v.transform.set_offset(v.transform.offset().map(|x| x * f64::from(factor)));
        }
    }
    /// The parts belong to no cut any more.
    pub fn invalidate_cut(&mut self) {
        self.cut_id = None;
        self.volumes.iter_mut().for_each(|v| v.cut_info = None);
    }
}

impl ModelVolume {
    fn remap_from(&mut self, src: &Self) {
        self.remap_shifted(src, self.source.mesh_offset);
    }
    /// `restore_painting` that keeps what is painted: adds the painting of a part that stood at `place`.
    pub fn add_painting(&mut self, src: &Self, place: orca_geometry::Transformation) {
        let mut mesh = (*src.mesh).clone();
        mesh.transform(place, true);
        let mut shift = orca_geometry::Transformation::default();
        shift.set_offset(self.source.mesh_offset);
        let pairs = [
            (&src.supported_facets, &mut self.supported_facets),
            (&src.seam_facets, &mut self.seam_facets),
            (&src.mmu_segmentation_facets, &mut self.mmu_segmentation_facets),
            (&src.fuzzy_skin_facets, &mut self.fuzzy_skin_facets),
        ];
        for (from, to) in pairs.into_iter().filter(|(from, _)| !from.is_empty()) {
            let painted = crate::TriangleSelector::remap_painting(&mesh, from, &self.mesh, shift, Some(&*to));
            if !painted.is_empty() {
                *to = painted;
            }
        }
    }
    fn remap_shifted(&mut self, src: &Self, shift: Vec3d) {
        if !src.is_model_part() {
            return;
        }
        let mut transform = orca_geometry::Transformation::default();
        transform.set_offset(shift);
        let transfer = |p: &crate::FacetsAnnotation| {
            crate::TriangleSelector::remap_painting(&src.mesh, p, &self.mesh, transform, None)
        };
        self.supported_facets = transfer(&src.supported_facets);
        self.seam_facets = transfer(&src.seam_facets);
        self.mmu_segmentation_facets = transfer(&src.mmu_segmentation_facets);
        self.fuzzy_skin_facets = transfer(&src.fuzzy_skin_facets);
    }
    fn copy_paint(&mut self, src: &Self) {
        self.supported_facets.clone_from(&src.supported_facets);
        self.seam_facets.clone_from(&src.seam_facets);
        self.mmu_segmentation_facets.clone_from(&src.mmu_segmentation_facets);
        self.fuzzy_skin_facets.clone_from(&src.fuzzy_skin_facets);
    }
}

impl ModelVolume {
    pub fn extruder_id(&self, object_config: &orca_config::DynamicConfig) -> i32 {
        self.config.int("extruder").filter(|&id| id != 0).or_else(|| object_config.int("extruder")).unwrap_or(1)
    }
}

impl ModelObject {
    /// ModelVolume::split with remap_paint disabled. The first part replaces
    /// the source volume and the others follow it in connected-component order.
    pub fn split_volume(&mut self, index: usize) -> Result<usize, orca_mesh::HullMergeRequired> {
        self.split_volume_with_paint(index, false)
    }
    pub fn split_volume_with_paint(
        &mut self,
        index: usize,
        remap: bool,
    ) -> Result<usize, orca_mesh::HullMergeRequired> {
        let src = &mut self.volumes[index];
        let meshes = src.mesh.split();
        if meshes.len() <= 1 {
            return Ok(1);
        }
        src.text_configuration = None;
        let mut parts = Vec::new();
        let extruder = src.extruder_id(&self.config);
        for mesh in meshes {
            if mesh.indices().is_empty() {
                continue;
            }
            let hull = orca_mesh::its_convex_hull(mesh.vertices())?;
            let mut part = ModelVolume::new(mesh, src.kind);
            if hull.indices().is_empty() {
                continue;
            }
            part.name = format!("{}_{}", src.name, parts.len() + 1);
            part.emboss_shape.clone_from(&src.emboss_shape);
            part.config.clone_from(&src.config);
            part.config.insert("extruder", orca_config::Value::Int(extruder));
            part.material_id.clone_from(&src.material_id);
            part.transform = src.transform;
            part.transform.set_offset(part.source.mesh_offset);
            part.translate(src.transform.offset());
            if remap {
                part.remap_from(src);
            }
            parts.push(part);
        }
        let count = parts.len();
        if count == 0 {
            return Ok(1);
        }
        // The first temporary part is discarded after transferring its mesh.
        parts[0].id = ObjectId::allocate(1);
        self.volumes.splice(index..=index, parts);
        Ok(count)
    }
}

impl Model {
    /// CLI convert_unit chooses metres before inches for the entire model,
    /// then scales only volumes belonging to objects below that threshold.
    pub fn small_unit_conversion(&self) -> Option<ConversionType> {
        const METRES: f64 = 0.008;
        const INCHES: f64 = 8.;
        let sizes: Vec<_> = self.objects.iter().map(ModelObject::stl_volume).collect();
        if sizes.iter().any(|&v| v < METRES) {
            Some(ConversionType::FromMeter)
        } else if self.objects.iter().zip(&sizes).any(|(o, &v)| {
            v < INCHES
                && o.cut_id.as_ref().is_none_or(|cut| {
                    cut.id == 0
                        || !self
                            .objects
                            .iter()
                            .zip(&sizes)
                            .any(|(other, &size)| other.cut_id.as_ref() == Some(cut) && size >= INCHES)
                })
        }) {
            Some(ConversionType::FromInch)
        } else {
            None
        }
    }
    pub fn convert_small_units(&mut self) {
        let Some(conversion) = self.small_unit_conversion() else { return };
        self.convert_small_units_from(conversion);
    }
    pub fn convert_small_units_from(&mut self, conversion: ConversionType) {
        let threshold = match conversion {
            ConversionType::FromMeter => 0.008,
            ConversionType::FromInch => 8.,
            _ => return,
        };
        let factor = conversion.factor();
        // The original scales shared geometry in place, then checks the
        // next object's *current* volume. Keep sharing within this model
        // without touching earlier snapshots that hold the same Arc.
        let mut aliases = std::collections::HashMap::new();
        for (i, object) in self.objects.iter().enumerate() {
            for (j, part) in object.volumes.iter().enumerate() {
                aliases.entry(Arc::as_ptr(&part.mesh)).or_insert_with(Vec::new).push((i, j));
            }
        }
        for i in 0..self.objects.len() {
            if self.objects[i].stl_volume() >= threshold {
                continue;
            }
            for j in 0..self.objects[i].volumes.len() {
                let part = &mut self.objects[i].volumes[j];
                let shared = aliases.remove(&Arc::as_ptr(&part.mesh)).unwrap();
                part.transform.set_offset(part.transform.offset().map(|v| v * f64::from(factor)));
                if conversion == ConversionType::FromMeter {
                    part.source.from_meters = true;
                } else {
                    part.source.from_inches = true;
                }
                let hull = part.convex_hull().ok().map(|h| {
                    let mut hull = TriangleMesh::new(Arc::unwrap_or_clone(h));
                    hull.scale([factor; 3]);
                    Arc::new(hull.into_its())
                });
                let its = Arc::unwrap_or_clone(std::mem::take(&mut part.mesh));
                let mut mesh = match part.loaded_stats {
                    Some(stats) => TriangleMesh::with_stats(its, stats),
                    None => TriangleMesh::new(its),
                };
                mesh.scale([factor; 3]);
                let stats = *mesh.stats();
                let mesh = Arc::new(mesh.into_its());
                let cache = crate::HullCache::default();
                cache.set(&mesh, hull);
                for &(object, volume) in &shared {
                    let v = &mut self.objects[object].volumes[volume];
                    v.mesh = mesh.clone();
                    v.loaded_stats = Some(stats);
                    v.hull = cache.clone();
                }
                aliases.insert(Arc::as_ptr(&mesh), shared);
            }
        }
    }
}

impl ModelObject {
    /// ModelObject::get_object_stl_stats accumulates in float and uses
    /// only the first instance, with the volume transform on the left.
    pub fn stl_volume(&self) -> f64 {
        let mut sum = 0_f32;
        for part in self.volumes.iter().filter(|v| v.is_model_part()) {
            let transform = self.instances.first().map_or(part.transform, |i| part.transform.compose(i.matrix(false)));
            let volume = part.loaded_stats.map_or_else(|| part.mesh.volume(), |s| s.volume);
            sum = (f64::from(sum) + f64::from(volume) * orca_mesh::determinant(transform).abs()) as f32;
        }
        f64::from(sum)
    }
}

#[test]
fn small_unit_conversion_uses_one_threshold_per_model() {
    let mut model = Model::default();
    for side in [0.02, 1., 2.] {
        model.add_object().add_volume(orca_mesh::its_make_cube(side, side, side), crate::ModelVolumeType::ModelPart);
    }
    let original = model.clone();
    model.convert_small_units();
    assert!(model.objects[0].volumes[0].source.from_meters);
    assert_eq!(model.objects[0].volumes[0].mesh.bounds().1[0], 10.);
    assert!(!model.objects[1].volumes[0].source.from_inches);
    assert_eq!(original.objects[0].volumes[0].mesh.bounds().1[0], 0.01);
    model.objects.remove(0);
    let cut = crate::CutId { id: 1, check_sum: 2, connectors_cnt: 3 };
    for object in &mut model.objects {
        object.cut_id = Some(cut.clone());
    }
    model.convert_small_units();
    assert!(!model.objects[0].volumes[0].source.from_inches);
    model.objects[0].cut_id = None;
    model.convert_small_units();
    assert!(model.objects[0].volumes[0].source.from_inches);
    assert_eq!(model.objects[0].volumes[0].mesh.bounds().1[0], 12.7);
    assert!(!model.objects[1].volumes[0].source.from_inches);
}

#[test]
fn unit_conversion_rechecks_the_shared_mesh_before_scaling_clone_offsets() {
    let mut model = Model::default();
    model.add_object().add_volume(orca_mesh::its_make_cube(0.02, 0.02, 0.02), crate::ModelVolumeType::ModelPart);
    let original = model.clone();
    model.objects.push(model.objects[0].duplicate());
    model.convert_small_units();
    let first = &model.objects[0].volumes[0];
    let second = &model.objects[1].volumes[0];
    assert_eq!(second.transform.offset(), original.objects[0].volumes[0].transform.offset());
    assert!(first.source.from_meters && !second.source.from_meters);
    assert!(Arc::ptr_eq(&first.mesh, &second.mesh));
    assert_eq!(second.mesh.bounds().1[0], 10.);
    assert_eq!(second.convex_hull().unwrap().bounds().1[0], 10.);
    assert_eq!(original.objects[0].volumes[0].mesh.bounds().1[0], 0.01);
}
