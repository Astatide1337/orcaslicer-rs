//! Native OrcaSlicer v2.5.5 Format/bbs_3mf.cpp and ProjectStrategy.hpp (AGPL-3.0).
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use orca_geometry::{Transformation, Vec3d};
use orca_mesh::IndexedTriangleSet;
use orca_model::{BrimPoint, Model, ModelVolumeType as Kind};
use roxmltree::{Document, Node};
use std::{
    collections::BTreeMap,
    io::{self, Cursor, Error, Read, Result},
    path::Path,
};
mod save;
pub use save::{backup_ids, escape, save_object_mesh, store_bbs_3mf};
mod archive;
pub use archive::*;
mod amf;
mod draco;
mod nano;
pub mod nanosvg;
mod svg;
pub use draco::{load_drc, store_drc};
pub use svg::{load_svg, load_svg_exact, parse_svg};
mod bbs;
mod prusa;
mod prusa_save;
pub use bbs::{load_bbs_3mf, load_plate, read_archive};
pub use prusa::load_3mf;
pub use prusa_save::store_3mf;
pub mod assemble;
mod displacement;
mod extras;
pub use extras::{EmbeddedPreset, PresetKind};
mod gltf;
mod resource_path;

// Assimp PretransformVertices::ApplyTransform skips near-identity matrices.
// Only do this after composing the hierarchy and comparing instances exactly.
fn scene_transform(m: [[f32; 4]; 4]) -> impl Fn([f32; 3]) -> [f32; 3] {
    const EPS: f32 = 10e-3;
    let identity = m.iter().enumerate().all(|(i, row)| {
        row.iter().enumerate().all(|(j, value)| {
            let center = if i == j { 1. } else { 0. };
            (center - EPS..=center + EPS).contains(value)
        })
    });
    move |[x, y, z]| {
        if identity { [x, y, z] } else { std::array::from_fn(|i| m[i][0] * x + m[i][1] * y + m[i][2] * z + m[i][3]) }
    }
}

pub use gltf::{GltfDiagnostic, load_gltf};
mod step;
pub use step::{StepOptions, load_step, load_step_exact, load_step_with_options};
mod fbx;
pub use fbx::load_fbx;
pub mod color;
pub mod color_smooth;
pub mod color_split;
mod mesh;
mod paint;
mod texture;
pub use texture::{TextureSet, obj_texture_colors, obj_texture_samples};
mod quantize;
pub use paint::ObjPalette;

/// Import Assimp-compatible geometry with a colour sample at each triangle
/// centroid, before palette clustering. CLI geometry imports ignore materials.
pub fn load_scene_samples(path: &Path) -> Result<(Model, Vec<[u8; 3]>)> {
    load_textured_scene(path, None)
}
/// Optionally retain this scene's decoded images and UVs for the import dialog.
pub fn load_textured_scene(path: &Path, mut preview: Option<&mut TextureSet>) -> Result<(Model, Vec<[u8; 3]>)> {
    if let Some(set) = preview.as_deref_mut() {
        set.reset();
    }
    if path.extension().is_some_and(|s| s.eq_ignore_ascii_case("fbx")) {
        fbx::read_scene(path, true, preview)
    } else {
        gltf::read_scene(path, true, preview)
    }
}

/// Apply the requested palette to sampled scene faces. Degenerate faces
/// removed during import must not silently shift material assignments.
pub fn paint_scene(path: &Path, palette: &mut ObjPalette) -> Result<Model> {
    let (mut model, samples) = load_scene_samples(path)?;
    let info = orca_mesh::obj::ObjInfo {
        face_colors: samples
            .into_iter()
            .map(|[r, g, b]| [r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.])
            .collect(),
        ..Default::default()
    };
    let [object] = model.objects.as_mut_slice() else { return Err(bad()) };
    palette.paint(object, &info)?;
    Ok(model)
}

mod picture;
mod sliced;
pub mod thumbnails;
pub use amf::load_amf;
pub use mesh::*;
pub use picture::Picture;
pub use sliced::{PlateNeeds, SkipPlate, Sliced, UsedFilament, UsedNozzle, Warning, read_plate_needs, read_skip_plate};

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, Default)]
    pub struct LoadStrategy: u32 {
        const ADD_DEFAULT_INSTANCES = 1;
        const CHECK_VERSION = 2;
        const LOAD_MODEL = 4;
        const LOAD_CONFIG = 8;
        const LOAD_AUXILIARY = 16;
        const SILENCE = 32;
        const IMPERIAL_UNITS = 64;
        const RESTORE = 0x1003c;
        /// Ours: every mesh and position as it was in memory when `SaveStrategy::EXACT` wrote it. Without this a mesh
        /// moves to its center again, which rounds its corners once more.
        const EXACT = 0x20000;
    }
    #[derive(Clone, Copy, Debug, Default)]
    pub struct SaveStrategy: u32 {
        const FULL_PATH_SOURCES = 1;
        const ZIP64 = 2;
        const PRODUCTION_EXT = 4;
        const SECURE_CONTENT_EXT = 8;
        const WITH_GCODE = 16;
        const SILENCE = 32;
        const SKIP_STATIC = 64;
        const SKIP_MODEL = 128;
        const WITH_SLICE_INFO = 256;
        const SKIP_AUXILIARY = 512;
        const USE_LOADED_ID = 1024;
        const SHARE_MESH = 2048;
        const SPLIT_MODEL = 0x1004;
        const MINIMAL_PUBLISHED = 8192;
        const WITH_STATISTICS = 16384;
        const ENCRYPTED = 0x100c;
        const BACKUP = 0x11074;
        /// Ours: all digits of the positions, where the format of the original has nine.
        const EXACT = 0x20000;
    }
}
#[derive(Default, Debug)]
pub struct Plate {
    pub settings: BTreeMap<String, String>,
    /// References read from model_settings.config, keyed by the original resource IDs.
    pub instances: Vec<BTreeMap<String, String>>,
    /// Current plate assignments (model object index, instance index) supplied by the plater on save.
    pub objects_and_instances: Vec<(usize, usize)>,
    /// The new G-code of the plate. Without it a file keeps what it had in `Project::parts`.
    pub sliced: Option<Sliced>,
    /// A smaller copy of the picture of the plate, as PNG.
    pub small_thumbnail: Option<Vec<u8>>,
}
pub struct Project {
    pub model: Model,
    pub config: DynamicConfig,
    pub substitutions: SubstitutionContext,
    /// The embedded presets that contributed substitutions, with ranges into the combined list.
    pub preset_substitutions: Vec<(PresetKind, String, std::ops::Range<usize>)>,
    pub from_prusa: bool,
    pub metadata: BTreeMap<String, String>,
    /// Added when saving, over everything else with the same name.
    pub new_metadata: Vec<(String, String)>,
    pub plates: Vec<Plate>,
    pub presets: Vec<EmbeddedPreset>,
    pub warnings: Vec<String>,
    /// Volume-local face indices in read order. Keep only the indices until
    /// logging so many corrupt annotations cannot expand into long strings.
    pub dropped_paint: Vec<usize>,
    /// OrcaSlicer or Bambu Studio wrote the file.
    pub native: bool,
    /// The version of the program that wrote it.
    pub version: FileVersion,
    /// Original package parts, including thumbnails, G-code, slice data and embedded profiles.
    pub parts: BTreeMap<String, Vec<u8>>,
    /// The only plate that a file is saved for (from 0 up). Its picture stands for the whole file.
    pub export_plate: Option<usize>,
}
impl Default for Project {
    fn default() -> Self {
        Self {
            model: Model::default(),
            config: DynamicConfig::default(),
            substitutions: SubstitutionContext::new(SubstitutionRule::Enable),
            preset_substitutions: vec![],
            from_prusa: false,
            metadata: BTreeMap::new(),
            new_metadata: vec![],
            plates: vec![],
            presets: vec![],
            warnings: vec![],
            dropped_paint: vec![],
            native: false,
            version: FileVersion::default(),
            parts: BTreeMap::new(),
            export_plate: None,
        }
    }
}
/// `Semver`: major, minor and patch, and whether it comes before the release with these numbers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileVersion {
    pub numbers: [i32; 3],
    pub prerelease: bool,
}
impl FileVersion {
    /// `semver_parse`: a fourth number joins the third, as in `02.08.01.55`.
    pub fn parse(text: &str) -> Option<Self> {
        if text.is_empty() || !text.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c)) {
            return None;
        }
        let text = text.split('+').next().unwrap_or_default();
        let (text, prerelease) = text.split_once('-').map_or((text, false), |t| (t.0, true));
        let parts: Vec<i32> = text.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
        let numbers = match parts[..] {
            [a, b] => [a, b, 0],
            [a, b, c] => [a, b, c],
            [a, b, c, d, ..] => [a, b, c * 100 + d],
            _ => return None,
        };
        Some(Self { numbers, prerelease })
    }
    pub fn is_before(&self, release: [i32; 3]) -> bool {
        self.numbers < release || self.numbers == release && self.prerelease
    }
}
fn bad() -> Error {
    Error::new(io::ErrorKind::InvalidData, "invalid project data")
}
fn xml(data: &[u8]) -> Result<Document<'_>> {
    let options = roxmltree::ParsingOptions { nodes_limit: NODES, ..Default::default() };
    Document::parse_with_options(std::str::from_utf8(data).map_err(|_| bad())?, options).map_err(|_| bad())
}
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}
/// The original compares names as they are written, with their prefixes.
fn attribute<'a>(n: Node<'a, '_>, key: &str) -> Option<&'a str> {
    let text = n.document().input_text();
    n.attributes().find(|a| a.name() == local(key) && text[a.range_qname()] == *key).map(|a| a.value())
}
fn attr<'a>(n: Node<'a, '_>, key: &str) -> &'a str {
    attribute(n, key).unwrap_or_default()
}
fn children<'a, 'b>(n: Node<'a, 'b>, tag: &'static str) -> impl Iterator<Item = Node<'a, 'b>> {
    let text = n.document().input_text();
    n.children().filter(move |c| c.tag_name().name() == local(tag) && text[c.range().start + 1..].starts_with(tag))
}
/// The number at the start of an attribute, 0 without one.
fn integer(n: Node<'_, '_>, key: &str) -> i32 {
    let text = attr(n, key);
    let sign = usize::from(text.starts_with(['-', '+']));
    let digits = text[sign..].bytes().take_while(u8::is_ascii_digit).count();
    text[..sign + digits].parse().unwrap_or_default()
}
/// `atof`
fn decimal(text: &str) -> f64 {
    let text = text.trim_ascii_start();
    let end = text.bytes().position(|b| !b.is_ascii_alphanumeric() && !b"+-.".contains(&b)).unwrap_or(text.len());
    (1..=end).rev().find_map(|end| text[..end].parse().ok()).unwrap_or_default()
}
/// A transform as the 3MF specification writes it. Anything but twelve numbers means none.
fn placement(text: &str) -> Transformation {
    let mut words: Vec<_> = text.split(' ').collect();
    words.dedup_by(|a, b| a.is_empty() && b.is_empty());
    // Only blanks at either end leave an empty word.
    let last = words.len() - 1;
    let mut index = 0..;
    words.retain(|w| index.next().is_some_and(|i| !w.is_empty() || i == 0 || i == last));
    if words.len() != 12 {
        return Transformation::default();
    }
    Transformation { matrix: std::array::from_fn(|i| std::array::from_fn(|j| decimal(words[j * 3 + i]))) }
}
/// What an instance gets from the transform of a build item: nothing if the transform flattens it.
fn of_instance(t: Transformation) -> Transformation {
    // Gaussian elimination with full pivoting, as in Eigen's `FullPivLU::isInvertible`.
    let mut m: [[f64; 3]; 3] = std::array::from_fn(|i| std::array::from_fn(|j| t.matrix[i][j]));
    let mut largest = 0.;
    let mut smallest = f64::INFINITY;
    for k in 0..3 {
        let places = (k..3).flat_map(|j| (k..3).map(move |i| (i, j)));
        let (i, j) = places.fold((k, k), |a, b| if m[b.0][b.1].abs() > m[a.0][a.1].abs() { b } else { a });
        m.swap(k, i);
        m.iter_mut().for_each(|row| row.swap(k, j));
        let pivot = m[k][k];
        largest = f64::max(largest, pivot.abs());
        smallest = f64::min(smallest, pivot.abs());
        if pivot == 0. {
            break;
        }
        for i in k + 1..3 {
            let factor = m[i][k] / pivot;
            let row = m[k];
            m[i].iter_mut().zip(row).skip(k + 1).for_each(|(v, p)| *v -= factor * p);
        }
    }
    let finite = t.matrix.iter().flatten().all(|v| v.is_finite());
    if finite && smallest > largest * (3. * f64::EPSILON) { t } else { Transformation::default() }
}
/// The mesh of an object as its file has it.
#[derive(Default)]
struct Shape<'a> {
    vertices: Vec<[f32; 3]>,
    faces: Vec<[i32; 3]>,
    /// Number of the face, number of the channel and what is painted.
    paint: Vec<(usize, usize, &'a str)>,
    properties: Vec<(usize, orca_mesh::FaceProperty)>,
}
impl<'a> Shape<'a> {
    fn read(object: Node<'a, '_>, channels: &[&str], budget: &mut usize) -> Result<Self> {
        let mut shape = Self::default();
        let scale = match attr(object.document().root_element(), "unit") {
            "inch" => 25.4,
            "foot" => 304.8,
            "meter" => 1000.,
            "micron" => 0.001,
            "centimeter" => 10.,
            _ => 1.,
        };
        let Some(mesh) = children(object, "mesh").next() else { return Ok(shape) };
        for v in children(mesh, "vertices").flat_map(|v| children(v, "vertex")) {
            *budget = budget.checked_sub(1).ok_or_else(bad)?;
            let point = ["x", "y", "z"].map(|k| scale * attr(v, k).parse::<f32>().unwrap_or_default());
            if !point.iter().all(|p| p.is_finite()) {
                return Err(bad());
            }
            shape.vertices.push(point);
        }
        for f in children(mesh, "triangles").flat_map(|v| children(v, "triangle")) {
            *budget = budget.checked_sub(1).ok_or_else(bad)?;
            let number = shape.faces.len();
            for (slot, channel) in channels.iter().enumerate().filter(|_| f.attributes().len() > 3) {
                if let Some(text) = attribute(f, channel) {
                    *budget = budget.checked_sub(text.len()).ok_or_else(bad)?;
                    shape.paint.push((number, slot, text))
                }
            }
            if let Some(text) = f.attribute("face_property") {
                shape.properties.push((number, face_property(text)));
            }
            shape.faces.push(["v1", "v2", "v3"].map(|k| integer(f, k)));
        }
        Ok(shape)
    }
    fn is_empty(&self) -> bool {
        self.vertices.is_empty() || self.faces.is_empty()
    }
}
fn face_property(text: &str) -> orca_mesh::FaceProperty {
    use orca_mesh::{FaceProperty, FaceType};
    let mut words = text.split_ascii_whitespace();
    let kind = match words.next() {
        Some("1") => FaceType::SmallOverhang,
        Some("2") => FaceType::SmallHole,
        Some("3") => FaceType::ExteriorAppearance,
        _ => FaceType::Normal,
    };
    let area = words.next().and_then(|s| s.parse().ok()).unwrap_or_default();
    FaceProperty { kind, area }
}
fn mesh_of(vertices: Vec<[f32; 3]>, faces: impl Iterator<Item = [i32; 3]>) -> Result<IndexedTriangleSet> {
    let faces = faces.map(|f| f.map(|i| usize::try_from(i).unwrap_or(usize::MAX))).collect();
    IndexedTriangleSet::new(vertices, faces).map_err(|_| bad())
}
fn paint(v: &mut orca_model::ModelVolume, face: usize, slot: usize, text: &str, dropped: &mut Vec<usize>) {
    let facets = match slot {
        0 => &mut v.supported_facets,
        1 => &mut v.seam_facets,
        2 => &mut v.mmu_segmentation_facets,
        3 => &mut v.fuzzy_skin_facets,
        _ => &mut v.texture_displacement_facets[slot - 4],
    };
    // Model.cpp discards an incomplete paint tree without losing the mesh.
    // set_triangle_from_string validates before committing any states.
    if !text.is_empty() && !facets.set_triangle_from_string(face, text) {
        dropped.push(face);
    }
}
/// Volumes without a name are called after their object.
fn name_volume(v: &mut orca_model::ModelVolume, object: &str, unnamed: &mut usize) {
    if v.name.is_empty() {
        *unnamed += 1;
        v.name = if *unnamed > 1 { format!("{object}_{unnamed}") } else { object.into() };
    }
}
/// Notes the file that the parts came from.
fn set_sources(model: &mut Model, path: &Path) {
    for (index, object) in model.objects.iter_mut().enumerate() {
        for (j, v) in object.volumes.iter_mut().enumerate() {
            if v.source.input_file.is_empty() && v.is_model_part() {
                v.source.input_file = path.to_string_lossy().into();
                v.source.object_idx.get_or_insert(index);
                v.source.volume_idx.get_or_insert(j);
            }
        }
    }
}
fn metadata(n: Node<'_, '_>) -> BTreeMap<String, String> {
    children(n, "metadata")
        .map(|m| (attr(m, "key").into(), m.attribute("value").or(m.text()).unwrap_or_default().into()))
        .collect()
}
fn matrix(s: &str) -> Result<Transformation> {
    if s.is_empty() {
        return Ok(Transformation::default());
    }
    let v = numbers(s)?;
    if !matches!(v.len(), 12 | 16) {
        return Err(bad());
    }
    Ok(Transformation {
        matrix: std::array::from_fn(|i| std::array::from_fn(|j| v[if v.len() == 12 { j * 3 + i } else { i * 4 + j }])),
    })
}
/// Eigen's `isApprox` for doubles.
fn is_approx(a: Vec3d, b: Vec3d) -> bool {
    let square = |v: Vec3d| (v[0] * v[0] + v[1] * v[1]) + v[2] * v[2];
    square(std::array::from_fn(|i| a[i] - b[i])) <= 1e-12 * 1e-12 * square(a).min(square(b))
}
fn numbers(s: &str) -> Result<Vec<f64>> {
    s.split_ascii_whitespace().map(|x| x.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(bad)).collect()
}
const TYPES: [(&str, Kind); 11] = {
    use Kind::*;
    [
        ("normal_part", ModelPart),
        ("negative_part", NegativeVolume),
        ("modifier_part", ParameterModifier),
        ("support_blocker", SupportBlocker),
        ("support_enforcer", SupportEnforcer),
        ("precise_seam_center", PreciseSeamCenter),
        ("precise_seam_left", PreciseSeamLeft),
        ("precise_seam_right", PreciseSeamRight),
        ("precise_seam_enforced", PreciseSeamEnforced),
        ("precise_seam_blocked", PreciseSeamBlocked),
        ("precise_seam_neutral", PreciseSeamNeutral),
    ]
};
fn kind(s: &str) -> Kind {
    TYPES.iter().find(|t| t.0 == s).map_or(Kind::ModelPart, |t| t.1)
}
const PAINT: [&str; 12] = [
    "paint_supports",
    "paint_seam",
    "paint_color",
    "paint_fuzzy_skin",
    "paint_texture_0",
    "paint_texture_1",
    "paint_texture_2",
    "paint_texture_3",
    "paint_texture_4",
    "paint_texture_5",
    "paint_texture_6",
    "paint_texture_7",
];
const SETTINGS: &str = "Metadata/model_settings.config";
const CONFIG: &str = "Metadata/project_settings.config";
const RANGES: &str = "Metadata/layer_config_ranges.xml";
const HEIGHTS: &str = "Metadata/layer_heights_profile.txt";
const BRIM: &str = "Metadata/brim_ear_points.txt";

fn option(c: &mut DynamicConfig, k: &str, v: &str, ctx: &mut SubstitutionContext) -> Result<()> {
    c.try_set_deserialize(k, v, ctx).map_err(|_| bad())?;
    Ok(())
}
fn profiles(parts: &BTreeMap<String, Vec<u8>>, p: &mut Project) -> Result<()> {
    if let Some(data) = parts.get(RANGES) {
        let doc = xml(data)?;
        for n in children(doc.root_element(), "object") {
            let i = attr(n, "id").parse::<usize>().map_err(|_| bad())?;
            let Some(obj) = p.model.objects.get_mut(i.wrapping_sub(1)) else { continue };
            for r in children(n, "range") {
                let mut c = DynamicConfig::default();
                for a in children(r, "option") {
                    option(&mut c, attr(a, "opt_key"), a.text().unwrap_or_default(), &mut p.substitutions)?
                }
                let z = ["min_z", "max_z"].map(|k| attr(r, k).parse::<f64>().unwrap_or_default());
                if !z.iter().all(|v| v.is_finite()) {
                    return Err(bad());
                }
                obj.layer_config_ranges.insert(z, c);
            }
        }
    }
    for name in [HEIGHTS, BRIM] {
        if let Some(data) = parts.get(name) {
            for line in std::str::from_utf8(data).map_err(|_| bad())?.lines() {
                if let Some((id, text)) = line.strip_prefix("object_id=").and_then(|s| s.split_once('|'))
                    && let Ok(i) = id.parse::<usize>()
                    && let Some(o) = p.model.objects.get_mut(i.wrapping_sub(1))
                {
                    if name == HEIGHTS {
                        let v = numbers(&text.replace(';', " "))?;
                        if v.len() > 4 && v.len() % 2 == 0 {
                            o.layer_height_profile.set(v)
                        }
                    } else {
                        for a in numbers(text)?.chunks_exact(4) {
                            o.brim_points.push(BrimPoint {
                                pos: [a[0] as f32, a[1] as f32, a[2] as f32],
                                head_front_radius: a[3] as f32,
                            })
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn volume_metadata(s: Node<'_, '_>, v: &mut orca_model::ModelVolume, ctx: &mut SubstitutionContext) -> Result<()> {
    let meta = metadata(s);
    for (k, value) in &meta {
        match k.as_str() {
            "name" => v.name = value.clone(),
            "texture_displacement" => {} // handled with the archive in bbs::Reader
            "matrix" => v.source.transform = matrix(value)?,
            "source_file" => v.source.input_file = value.clone(),
            "source_object_id" => v.source.object_idx = value.parse().ok(),
            "source_volume_id" => v.source.volume_idx = value.parse().ok(),
            "source_offset_x" | "source_offset_y" | "source_offset_z" => {
                v.source.mesh_offset[usize::from(k.as_bytes()[14] - b'x')] = value.parse().unwrap_or_default()
            }
            "source_in_inches" => v.source.from_inches = value == "1",
            "source_in_meters" => v.source.from_meters = value == "1",
            "volume_type" | "part_type" => v.kind = kind(value),
            "modifier" if value == "1" => v.kind = Kind::ParameterModifier,
            k if k.starts_with("precise_seam_config:") || k == "precise_seam_type" => {}
            _ => option(&mut v.config, k, value, ctx)?,
        }
    }
    if v.kind == Kind::ParameterModifier
        && let Some(mode) = meta.get("precise_seam_type").map(|s| kind(s))
        && mode as i32 >= 5
    {
        v.kind = mode
    }
    if v.kind as i32 >= 5 {
        for (k, x) in &meta {
            if let Some(k) = k.strip_prefix("precise_seam_config:") {
                option(&mut v.config, k, x, ctx)?
            }
        }
    }
    Ok(())
}
