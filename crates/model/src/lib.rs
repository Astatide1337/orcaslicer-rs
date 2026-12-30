//! Model.hpp and Model.cpp. Objects own volumes and instances in insertion order.
mod metadata;
mod placement;
pub use metadata::*;
mod edit;
pub use edit::*;
pub mod custom_gcode;
mod selector;
use orca_config::DynamicConfig;
use orca_geometry::{BoundingBoxf3, Transformation, Vec3d, Vec3f};
use orca_mesh::IndexedTriangleSet;
pub use selector::*;
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(pub usize);
impl ObjectId {
    /// Numbers for `count` things of which this is the first.
    pub fn allocate(count: usize) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        Self(NEXT.fetch_add(count, Ordering::Relaxed))
    }
}

#[derive(Debug, Clone)]
pub struct ModelMaterial {
    pub id: ObjectId,
    pub attributes: BTreeMap<String, String>,
    pub config: DynamicConfig,
}

#[derive(Debug, Clone)]
pub struct Model {
    pub id: ObjectId,
    pub objects: Vec<ModelObject>,
    pub materials: BTreeMap<String, ModelMaterial>,
    pub plates_custom_gcodes: BTreeMap<usize, custom_gcode::Info>,
    pub custom_gcode: custom_gcode::Info,
}
impl Default for Model {
    fn default() -> Self {
        // Model constructs its wipe tower before materials or objects.
        Self {
            id: ObjectId::allocate(2),
            objects: vec![],
            materials: BTreeMap::new(),
            plates_custom_gcodes: BTreeMap::new(),
            custom_gcode: Default::default(),
        }
    }
}
impl Model {
    pub fn add_material(&mut self, name: impl Into<String>) -> &mut ModelMaterial {
        self.materials.entry(name.into()).or_insert_with(|| ModelMaterial {
            id: ObjectId::allocate(2),
            attributes: BTreeMap::new(),
            config: DynamicConfig::default(),
        })
    }
    pub fn add_object(&mut self) -> &mut ModelObject {
        self.objects.push(ModelObject::default());
        self.objects.last_mut().unwrap()
    }
    pub fn bounding_box_exact(&self) -> BoundingBoxf3 {
        merged(self.objects.iter().map(ModelObject::bounding_box_exact))
    }
    pub fn bounding_box_approx(&self) -> BoundingBoxf3 {
        merged(self.objects.iter().map(ModelObject::bounding_box_approx))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ModelVolumeType {
    Invalid = -1,
    ModelPart,
    NegativeVolume,
    ParameterModifier,
    SupportBlocker,
    SupportEnforcer,
    PreciseSeamCenter,
    PreciseSeamLeft,
    PreciseSeamRight,
    PreciseSeamEnforced,
    PreciseSeamBlocked,
    PreciseSeamNeutral,
}
impl ModelVolumeType {
    pub fn is_precise_seam_strong(self) -> bool {
        matches!(self, Self::PreciseSeamCenter | Self::PreciseSeamLeft | Self::PreciseSeamRight)
    }
    pub fn is_precise_seam_weak(self) -> bool {
        matches!(self, Self::PreciseSeamEnforced | Self::PreciseSeamBlocked | Self::PreciseSeamNeutral)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Source {
    pub transform: Transformation,
    pub input_file: String,
    pub mesh_offset: Vec3d,
    pub object_idx: Option<usize>,
    pub volume_idx: Option<usize>,
    pub from_inches: bool,
    pub from_meters: bool,
    pub builtin: bool,
}

#[derive(Debug, Clone)]
pub struct CutInfo {
    pub connector_type: i32,
    pub radius_tolerance: f32,
    pub height_tolerance: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutId {
    pub id: usize,
    pub check_sum: usize,
    pub connectors_cnt: usize,
}

/// The convex hull of a mesh, which copies of a volume share as long as they keep that mesh.
#[derive(Debug, Clone, Default)]
struct HullCache(Arc<std::sync::Mutex<Option<KnownHull>>>);
type KnownHull = (std::sync::Weak<IndexedTriangleSet>, Arc<IndexedTriangleSet>);
impl HullCache {
    fn get(&self, mesh: &Arc<IndexedTriangleSet>) -> Option<Arc<IndexedTriangleSet>> {
        let known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        known.as_ref().filter(|(source, _)| source.ptr_eq(&Arc::downgrade(mesh))).map(|(_, hull)| hull.clone())
    }
    fn set(&self, mesh: &Arc<IndexedTriangleSet>, hull: Option<Arc<IndexedTriangleSet>>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = hull.map(|h| (Arc::downgrade(mesh), h));
    }
}

/// Archive-backed displacement data follows its volume across project imports.
/// Image slots never refer to local files.
#[derive(Debug, Clone)]
pub struct DisplacementStack {
    pub settings: Vec<u8>,
    pub images: [Option<Vec<u8>>; 8],
}

#[derive(Debug, Clone)]
pub struct ModelVolume {
    /// CutUtils.cpp marks the lower volumes of a cut kept as parts.
    pub from_upper: bool,
    pub cut_info: Option<CutInfo>,
    pub id: ObjectId,
    pub name: String,
    pub kind: ModelVolumeType,
    pub mesh: Arc<IndexedTriangleSet>,
    hull: HullCache,
    /// What was found when the mesh was read and repaired, before it was moved to its center.
    pub loaded_stats: Option<orca_mesh::TriangleMeshStats>,
    pub transform: Transformation,
    pub source: Source,
    pub text_configuration: Option<TextConfiguration>,
    pub emboss_shape: Option<EmbossShape>,
    pub config: DynamicConfig,
    pub supported_facets: FacetsAnnotation,
    pub seam_facets: FacetsAnnotation,
    pub mmu_segmentation_facets: FacetsAnnotation,
    pub fuzzy_skin_facets: FacetsAnnotation,
    pub displacement: Option<Arc<DisplacementStack>>,
    pub texture_displacement_facets: [FacetsAnnotation; 8],
    pub material_id: String,
}
impl ModelVolume {
    fn new(mut mesh: IndexedTriangleSet, kind: ModelVolumeType) -> Self {
        let (lo, hi) = mesh.bounds();
        let shift = std::array::from_fn(|i| (lo[i] as f64 + hi[i] as f64) / 2.);
        // ModelVolume constructs its hull before center_geometry_after_creation.
        // Rounding the translated f32 vertices first changes coplanar membership.
        let mut hull = None;
        if shift != [0.; 3] {
            let delta = shift.map(|x| -(x as f32));
            hull = orca_mesh::its_convex_hull(mesh.vertices()).ok().map(|mut h| {
                h.translate(delta);
                Arc::new(h)
            });
            mesh.translate(delta);
        }
        let mesh = Arc::new(mesh);
        let mut volume = Self::sharing(mesh, kind);
        volume.hull.set(&volume.mesh, hull);
        volume.transform.set_offset(shift);
        volume.source.mesh_offset = shift;
        volume
    }
    /// A volume with the mesh of another one, which is already in its center.
    fn sharing(mesh: Arc<IndexedTriangleSet>, kind: ModelVolumeType) -> Self {
        // Volume, config, four paint channels and eight displacement channels.
        Self {
            id: ObjectId::allocate(14),
            from_upper: true,
            cut_info: None,
            text_configuration: None,
            emboss_shape: None,
            name: String::new(),
            kind,
            hull: Default::default(),
            mesh,
            loaded_stats: None,
            transform: Transformation::default(),
            source: Source::default(),
            config: DynamicConfig::default(),
            supported_facets: Default::default(),
            seam_facets: Default::default(),
            mmu_segmentation_facets: Default::default(),
            fuzzy_skin_facets: Default::default(),
            displacement: None,
            texture_displacement_facets: Default::default(),
            material_id: String::new(),
        }
    }
    pub fn is_model_part(&self) -> bool {
        self.kind == ModelVolumeType::ModelPart
    }
    pub fn is_modifier(&self) -> bool {
        self.kind == ModelVolumeType::ParameterModifier
    }
}

/// ModelInstanceEPrintVolumeState in Model.hpp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintVolumeState {
    Inside,
    Limited,
    PartlyOutside,
    FullyOutside,
}

#[derive(Debug, Clone)]
pub struct ModelInstance {
    pub print_volume_state: PrintVolumeState,
    pub loaded_id: Option<usize>,
    pub assemble: Option<(Transformation, Vec3d)>,
    pub id: ObjectId,
    pub transform: Transformation,
    pub printable: bool,
}
impl ModelInstance {
    pub fn is_printable(&self, object: &ModelObject) -> bool {
        object.printable && self.printable && self.print_volume_state == PrintVolumeState::Inside
    }

    pub fn matrix(&self, dont_translate: bool) -> Transformation {
        let mut t = self.transform;
        if dont_translate {
            t.set_offset([0.; 3]);
        }
        t
    }
    pub fn transform_vector(&self, v: Vec3d, dont_translate: bool) -> Vec3d {
        self.matrix(dont_translate).transform_point(v)
    }
    pub fn transform_mesh(&self, mesh: &mut IndexedTriangleSet, dont_translate: bool) {
        mesh.transform(self.matrix(dont_translate), false)
    }
    pub fn transform_bounding_box(&self, b: BoundingBoxf3, dont_translate: bool) -> BoundingBoxf3 {
        b.transformed(self.matrix(dont_translate))
    }
}

#[derive(Debug, Clone, Default)]
pub struct BrimPoint {
    pub pos: Vec3f,
    pub head_front_radius: f32,
}

#[derive(Debug, Clone)]
pub struct ModelObject {
    pub cut_id: Option<CutId>,
    /// The number of the object in the names of files, if the project that it comes from says one.
    pub backup_id: Option<u32>,
    pub id: ObjectId,
    pub name: String,
    pub input_file: String,
    pub volumes: Vec<ModelVolume>,
    pub instances: Vec<ModelInstance>,
    pub config: DynamicConfig,
    pub layer_height_profile: LayerHeightProfile,
    pub layer_config_ranges: LayerConfigRanges,
    pub brim_points: Vec<BrimPoint>,
    pub origin_translation: Vec3d,
    pub auto_drop: bool,
    pub printable: bool,
}
impl Default for ModelObject {
    fn default() -> Self {
        let id = ObjectId::allocate(3);
        Self {
            id,
            name: String::new(),
            input_file: String::new(),
            cut_id: None,
            backup_id: None,
            volumes: vec![],
            instances: vec![],
            config: DynamicConfig::default(),
            layer_height_profile: LayerHeightProfile::new(ObjectId(id.0 + 2)),
            layer_config_ranges: Default::default(),
            brim_points: vec![],
            origin_translation: [0.; 3],
            auto_drop: true,
            printable: true,
        }
    }
}

fn merged(boxes: impl Iterator<Item = BoundingBoxf3>) -> BoundingBoxf3 {
    let mut result = BoundingBoxf3::default();
    for b in boxes.filter(|b| b.defined) {
        result.merge(b.min);
        result.merge(b.max);
    }
    result
}

impl ModelObject {
    pub fn add_volume(&mut self, mesh: IndexedTriangleSet, kind: ModelVolumeType) -> &mut ModelVolume {
        self.volumes.push(ModelVolume::new(mesh, kind));
        self.volumes.last_mut().unwrap()
    }
    pub fn add_shared_volume(&mut self, mesh: Arc<IndexedTriangleSet>, kind: ModelVolumeType) -> &mut ModelVolume {
        self.volumes.push(ModelVolume::sharing(mesh, kind));
        self.volumes.last_mut().unwrap()
    }
    pub fn add_instance(&mut self, transform: Transformation) -> &mut ModelInstance {
        self.instances.push(ModelInstance {
            print_volume_state: PrintVolumeState::Inside,
            loaded_id: None,
            assemble: None,
            id: ObjectId::allocate(1),
            transform,
            printable: true,
        });
        self.instances.last_mut().unwrap()
    }
    fn bounds(&self, instance: Option<Transformation>, all: bool) -> BoundingBoxf3 {
        let mut b = BoundingBoxf3::default();
        for v in self.volumes.iter().filter(|v| all || v.is_model_part()) {
            let t = instance.map_or(v.transform, |m| m.compose(v.transform));
            for p in v.mesh.vertices() {
                b.merge(t.transform_point(p.map(f64::from)));
            }
        }
        b
    }
    pub fn raw_mesh_bounding_box(&self) -> BoundingBoxf3 {
        self.bounds(None, false)
    }
    pub fn full_raw_mesh_bounding_box(&self) -> BoundingBoxf3 {
        self.bounds(None, true)
    }
    pub fn raw_bounding_box(&self) -> Option<BoundingBoxf3> {
        Some(self.instance_bounding_box(self.instances.first()?, true))
    }
    pub fn instance_bounding_box(&self, instance: &ModelInstance, dont_translate: bool) -> BoundingBoxf3 {
        self.bounds(Some(instance.matrix(dont_translate)), false)
    }
    pub fn bounding_box_exact(&self) -> BoundingBoxf3 {
        merged(self.instances.iter().map(|i| self.instance_bounding_box(i, false)))
    }
    pub fn bounding_box_approx(&self) -> BoundingBoxf3 {
        let raw = self.raw_mesh_bounding_box();
        merged(self.instances.iter().map(|i| i.transform_bounding_box(raw, false)))
    }
    pub fn raw_mesh(&self) -> IndexedTriangleSet {
        self.model_parts(false)
    }
    /// The model parts with the triangles of mirrored parts turned to face outwards.
    pub fn raw_indexed_triangle_set(&self) -> IndexedTriangleSet {
        self.model_parts(true)
    }
    fn model_parts(&self, fix_left_handed: bool) -> IndexedTriangleSet {
        let mut result = IndexedTriangleSet::default();
        for volume in self.volumes.iter().filter(|v| v.is_model_part()) {
            let mut mesh = (*volume.mesh).clone();
            mesh.transform(volume.transform, fix_left_handed);
            result.merge(&mesh);
        }
        result
    }
    pub fn mesh(&self) -> IndexedTriangleSet {
        let raw = self.raw_mesh();
        let mut result = IndexedTriangleSet::default();
        for instance in &self.instances {
            let mut mesh = raw.clone();
            instance.transform_mesh(&mut mesh, false);
            result.merge(&mesh);
        }
        result
    }
    pub fn merge(&mut self) {
        if self.volumes.len() == 1 {
            return;
        }
        // ModelObject::merge combines local meshes, including modifiers.
        let mut mesh = IndexedTriangleSet::default();
        for v in self.volumes.drain(..) {
            if !v.mesh.indices().is_empty() {
                mesh.merge(&v.mesh)
            }
        }
        self.add_volume(mesh, ModelVolumeType::ModelPart);
    }
}

impl ModelObject {
    /// Moves the last instance of several to a copy of the object.
    pub fn split_last_instance(&mut self) -> Option<Self> {
        let last = self.instances.pop()?;
        if self.instances.is_empty() {
            self.instances.push(last);
            return None;
        }
        let others = std::mem::replace(&mut self.instances, vec![last]);
        let copy = self.duplicate();
        self.instances = others;
        Some(copy)
    }
    /// Model::add_object(const ModelObject&) duplicates the whole instance list.
    pub fn duplicate(&self) -> Self {
        let mut copy = self.clone();
        copy.id = ObjectId::allocate(3);
        copy.backup_id = None;
        for volume in &mut copy.volumes {
            volume.id = ObjectId::allocate(14);
        }
        for instance in &mut copy.instances {
            instance.id = ObjectId::allocate(1);
            instance.loaded_id = None;
            instance.print_volume_state = PrintVolumeState::Inside;
        }
        // ModelObject::assign_new_unique_ids_recursive assigns the layer
        // profile again after the volumes and instances.
        copy.layer_height_profile.id = ObjectId::allocate(1);
        copy
    }
}
