//! ModelObject::split and ModelObject::convert_units.
use crate::{ModelObject, ModelVolume, ObjectId, Source};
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

impl ModelVolume {
    fn remap_from(&mut self, src: &Self) {
        if !src.is_model_part() {
            return;
        }
        let mut transform = orca_geometry::Transformation::default();
        transform.set_offset(self.source.mesh_offset);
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
