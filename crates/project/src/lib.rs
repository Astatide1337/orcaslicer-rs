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
pub use save::{backup_ids, save_object_mesh, store_bbs_3mf};
mod archive;
pub use archive::*;
mod amf;
pub mod assemble;
mod extras;
pub use extras::{EmbeddedPreset, PresetKind};
mod mesh;
mod picture;
mod sliced;
pub use amf::load_amf;
pub use mesh::*;
pub use picture::Picture;
pub use sliced::{Sliced, UsedFilament, Warning};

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
    pub metadata: BTreeMap<String, String>,
    /// Added when saving, over everything else with the same name.
    pub new_metadata: Vec<(String, String)>,
    pub plates: Vec<Plate>,
    pub presets: Vec<EmbeddedPreset>,
    pub warnings: Vec<String>,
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
            metadata: BTreeMap::new(),
            new_metadata: vec![],
            plates: vec![],
            presets: vec![],
            warnings: vec![],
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
    Document::parse_with_options(
        std::str::from_utf8(data).map_err(|_| bad())?,
        roxmltree::ParsingOptions { nodes_limit: 4_000_000, ..Default::default() },
    )
    .map_err(|_| bad())
}
fn attr<'a>(n: Node<'a, '_>, key: &str) -> &'a str {
    n.attributes().find(|a| a.name() == key).map_or("", |a| a.value())
}
fn children<'a, 'b>(n: Node<'a, 'b>, tag: &'static str) -> impl Iterator<Item = Node<'a, 'b>> {
    n.children().filter(move |c| c.tag_name().name() == tag)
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
const ROOT: &str = "3D/3dmodel.model";
const SETTINGS: &str = "Metadata/model_settings.config";
const CONFIG: &str = "Metadata/project_settings.config";
const RANGES: &str = "Metadata/layer_config_ranges.xml";
const HEIGHTS: &str = "Metadata/layer_heights_profile.txt";
const BRIM: &str = "Metadata/brim_ear_points.txt";

pub fn load_bbs_3mf(path: &Path, flags: LoadStrategy) -> Result<Project> {
    load(path, flags, false, 0)
}
/// Without the objects that are not on the plate with this number.
pub fn load_plate(path: &Path, flags: LoadStrategy, plate: usize) -> Result<Project> {
    load(path, flags, false, plate)
}
pub fn load_3mf(path: &Path, check_version: bool) -> Result<Project> {
    let mut flags = LoadStrategy::LOAD_MODEL | LoadStrategy::LOAD_CONFIG;
    flags.set(LoadStrategy::CHECK_VERSION, check_version);
    load(path, flags, true, 0)
}
fn load(path: &Path, flags: LoadStrategy, prusa: bool, only_plate: usize) -> Result<Project> {
    let mut p = Project::default();
    let mut parts =
        read_parts(path, |name| flags.contains(LoadStrategy::LOAD_AUXILIARY) || !name.starts_with("Auxiliaries/"))?;
    if flags.contains(LoadStrategy::RESTORE) {
        archive::restore(path, &mut parts)?;
    }
    if flags.contains(LoadStrategy::LOAD_CONFIG) {
        if let Some(data) = parts.get(CONFIG)
            && let Err(e) = p.config.load_json(data, &mut p.substitutions, true)
        {
            p.warnings.push(format!("{CONFIG} {e:?}"))
        }
        extras::presets(&parts, &mut p);
        if prusa && let Some(data) = parts.get("Metadata/Slic3r_PE.config") {
            p.config
                .load_ini(std::str::from_utf8(data).map_err(|_| bad())?, &mut p.substitutions)
                .map_err(|_| bad())?;
        }
    }
    if flags.contains(LoadStrategy::LOAD_MODEL) {
        let docs = parts
            .iter()
            .filter(|(k, _)| k.ends_with(".model"))
            .map(|(k, d)| Ok((k.as_str(), xml(d)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        let main = if prusa {
            ROOT
        } else {
            let rels = xml(parts.get("_rels/.rels").ok_or_else(bad)?)?;
            for r in children(rels.root_element(), "Relationship") {
                let key = match attr(r, "Type").rsplit('/').next() {
                    Some("cover-thumbnail-middle") => "Thumbnail_Middle",
                    Some("cover-thumbnail-small") => "Thumbnail_Small",
                    _ => continue,
                };
                p.metadata.insert(key.into(), attr(r, "Target").into());
            }
            let name = children(rels.root_element(), "Relationship")
                .find(|r| attr(*r, "Type").ends_with("/3dmodel"))
                .ok_or_else(bad)?;
            *docs.get_key_value(attr(name, "Target").trim_start_matches('/')).ok_or_else(bad)?.0
        };
        let root = docs.get(main).ok_or_else(bad)?.root_element();
        if root.tag_name().name() != "model" {
            return Err(bad());
        }
        for m in children(root, "metadata") {
            let key = attr(m, "name");
            let value = m.text().unwrap_or_default();
            if prusa
                && flags.contains(LoadStrategy::CHECK_VERSION)
                && key == "slic3rpe:Version3mf"
                && value.parse::<u32>().unwrap_or_default() > 2
            {
                return Err(bad());
            }
            p.metadata.insert(key.into(), value.into());
        }
        let written_by = |program| p.metadata.get("Application").and_then(|v| v.strip_prefix(program));
        let generator = written_by("BambuStudio-").or_else(|| written_by("OrcaSlicer-"));
        let orca = p.metadata.get("OrcaSlicer").and_then(|v| FileVersion::parse(v));
        p.native = generator.is_some() || orca.is_some();
        p.version = orca.or_else(|| FileVersion::parse(generator?)).unwrap_or_default();
        let legacy = prusa && p.metadata.get("slic3rpe:Version3mf").is_none_or(|s| s == "0");
        let settings_text = parts
            .get(if prusa { "Metadata/Slic3r_PE_model.config" } else { SETTINGS })
            .map(|s| std::str::from_utf8(s).map_err(|_| bad()))
            .transpose()?
            .map(|s| {
                if s.contains("<slic3rpe:") && !s.contains("xmlns:slic3rpe=") {
                    std::borrow::Cow::Owned(s.replacen(
                        "<config>",
                        r#"<config xmlns:slic3rpe="http://schemas.slic3r.org/3mf/2017/06">"#,
                        1,
                    ))
                } else {
                    std::borrow::Cow::Borrowed(s)
                }
            });
        let settings = settings_text.as_deref().map(|s| xml(s.as_bytes())).transpose()?;
        let mut build_ids = std::collections::BTreeSet::new();
        let mut legacy_drop = std::collections::BTreeSet::new();
        for i in children(root, "build").flat_map(|b| children(b, "item")) {
            build_ids.insert(attr(i, "objectid"));
            if attr(i, "auto_drop") == "0" {
                legacy_drop.insert(attr(i, "objectid"));
            }
        }
        let config = settings.as_ref().map(Document::root_element);
        if let Some(c) = config {
            for n in children(c, "plate") {
                p.plates.push(Plate {
                    settings: metadata(n),
                    instances: children(n, "model_instance").map(metadata).collect(),
                    ..Plate::default()
                })
            }
        }
        let mut objects = BTreeMap::new();
        for (&name, doc) in &docs {
            for n in children(doc.root_element(), "resources").flat_map(|r| children(r, "object")) {
                if objects.insert((name, attr(n, "id")), n).is_some() {
                    return Err(bad());
                }
            }
        }
        let mut shared = BTreeMap::new();
        let mut ids = BTreeMap::new();
        // Limit expansion independently of the compressed input. A compact
        // component graph may reference the same mesh or metadata many times.
        let mut budget = 8_000_000usize;
        let mut text_left = LIMIT as usize;
        for item in children(root, "build").flat_map(|b| children(b, "item")) {
            let id = attr(item, "objectid");
            let index = *ids.entry(id).or_insert_with(|| {
                p.model.add_object();
                p.model.objects.len() - 1
            });
            budget = budget.checked_sub(16).ok_or_else(bad)?;
            let obj = &mut p.model.objects[index];
            let instance = obj.add_instance(matrix(attr(item, "transform"))?);
            instance.printable = attr(item, "printable") != "0";
            if obj.instances.len() == 1 {
                obj.auto_drop = !legacy_drop.contains(id)
            }
            if obj.instances.len() > 1 {
                continue;
            }
            let resource = objects.get(&(main, id)).ok_or_else(bad)?;
            let settings = config.and_then(|c| children(c, "object").find(|n| attr(*n, "id") == id));
            obj.name = attr(*resource, "name").into();
            if p.native
                && let Some(number) = attr(*resource, "UUID").strip_suffix("-61cb-4c03-9d28-80fed5dfa1dc")
            {
                obj.backup_id = u32::from_str_radix(number, 16).ok().filter(|n| *n <= i32::MAX as u32);
            }
            if prusa {
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                if legacy && build_ids.len() == 1 {
                    obj.name = stem.into_owned()
                } else if obj.name.is_empty() {
                    obj.name = format!("{stem}_{}", index + 1)
                }
            }
            if let Some(s) = settings {
                if let Some(value) = s.attribute("auto_drop") {
                    obj.auto_drop = value != "0"
                }
                for (k, v) in metadata(s) {
                    if k == "name" { obj.name = v } else { option(&mut obj.config, &k, &v, &mut p.substitutions)? }
                }
            }
            if obj.name.is_empty() && !prusa {
                obj.name = format!("Object_{}", index + 1)
            }
            if !prusa && !obj.config.has("extruder") {
                option(&mut obj.config, "extruder", "1", &mut p.substitutions)?
            }
            let mut stack = vec![(main, id, Transformation::default(), 0)];
            let object_name = obj.name.clone();
            let mut unnamed = 0;
            while let Some((file, key, t, depth)) = stack.pop() {
                if depth > 64 {
                    return Err(bad());
                }
                budget = budget.checked_sub(128).ok_or_else(bad)?;
                let n = *objects.get(&(file, key)).ok_or_else(bad)?;
                if let Some(components) = children(n, "components").next() {
                    for c in components.children().rev().filter(|c| c.tag_name().name() == "component") {
                        if stack.len() > 65536 {
                            return Err(bad());
                        }
                        let target = attr(c, "path").trim_start_matches('/');
                        stack.push((
                            if target.is_empty() { file } else { target },
                            attr(c, "objectid"),
                            t.compose(matrix(attr(c, "transform"))?),
                            depth + 1,
                        ));
                    }
                    continue;
                }
                let mesh = children(n, "mesh").next().ok_or_else(bad)?;
                let scale = match attr(n.document().root_element(), "unit") {
                    "inch" => 25.4,
                    "foot" => 304.8,
                    "meter" => 1000.,
                    "micron" => 0.001,
                    "centimeter" => 10.,
                    _ => 1.,
                };
                let mut vertices = vec![];
                let mut faces: Vec<orca_mesh::Face> = vec![];
                let mut paint = vec![];
                let mut properties = vec![];
                for v in children(mesh, "vertices").flat_map(|v| children(v, "vertex")) {
                    budget = budget.checked_sub(1).ok_or_else(bad)?;
                    let point = ["x", "y", "z"].map(|k| attr(v, k).parse::<f32>().unwrap_or_default() * scale);
                    if !point.iter().all(|p| p.is_finite()) {
                        return Err(bad());
                    }
                    vertices.push(point);
                }
                for f in children(mesh, "triangles").flat_map(|v| children(v, "triangle")) {
                    budget = budget.checked_sub(1).ok_or_else(bad)?;
                    for a in f.attributes() {
                        let channels: &[&str] = if prusa {
                            &["custom_supports", "custom_seam", "mmu_segmentation", "fuzzy_skin"]
                        } else {
                            &PAINT
                        };
                        if let Some(slot) = channels.iter().position(|&s| s == a.name()) {
                            budget = budget.checked_sub(a.value().len()).ok_or_else(bad)?;
                            paint.push((faces.len(), slot, a.value()))
                        }
                    }
                    if !prusa && let Some(text) = f.attribute("face_property") {
                        use orca_mesh::{FaceProperty, FaceType};
                        let mut words = text.split_ascii_whitespace();
                        let kind = match words.next() {
                            Some("1") => FaceType::SmallOverhang,
                            Some("2") => FaceType::SmallHole,
                            Some("3") => FaceType::ExteriorAppearance,
                            _ => FaceType::Normal,
                        };
                        let area = words.next().and_then(|s| s.parse().ok()).unwrap_or_default();
                        properties.push((faces.len(), FaceProperty { kind, area }));
                    }
                    faces.push(["v1", "v2", "v3"].map(|k| attr(f, k).parse().unwrap_or_default()));
                }
                let mut partitions = vec![];
                if prusa && let Some(s) = settings {
                    for part in children(s, "volume") {
                        let lo = attr(part, "firstid").parse::<usize>().map_err(|_| bad())?;
                        let hi = attr(part, "lastid").parse::<usize>().map_err(|_| bad())?;
                        partitions.push((Some(part), lo, hi));
                    }
                }
                if partitions.is_empty() {
                    let part = settings.and_then(|s| {
                        let mut parts = children(s, "part").filter(|v| attr(*v, "id") == key);
                        let first = parts.next()?;
                        children(s, "part").nth(obj.volumes.len()).filter(|v| attr(*v, "id") == key).or(Some(first))
                    });
                    partitions.push((part, 0, faces.len().checked_sub(1).ok_or_else(bad)?));
                }
                for (part, lo, hi) in partitions {
                    let mut its = if prusa {
                        let selected = faces.get(lo..=hi).ok_or_else(bad)?;
                        let min = *selected.iter().flatten().min().ok_or_else(bad)?;
                        let max = *selected.iter().flatten().max().ok_or_else(bad)?;
                        let points = vertices.get(min..=max).ok_or_else(bad)?;
                        budget = budget.checked_sub(points.len() + selected.len()).ok_or_else(bad)?;
                        IndexedTriangleSet::new(points.to_vec(), selected.iter().map(|f| f.map(|x| x - min)).collect())
                    } else {
                        IndexedTriangleSet::new(std::mem::take(&mut vertices), std::mem::take(&mut faces))
                    }
                    .map_err(|_| bad())?;
                    for &(i, property) in &properties {
                        its.properties_mut()[i] = property;
                    }
                    if legacy && obj.instances.len() == 1 {
                        its.transform(std::mem::take(&mut obj.instances[0].transform), false)
                    }
                    if its.indices().is_empty() {
                        return Err(bad());
                    }
                    if its.volume() < 0. {
                        its.flip_triangles()
                    }
                    let j = obj.volumes.len();

                    let v = obj.add_volume(its, part.map_or(Kind::ModelPart, |s| kind(attr(s, "subtype"))));
                    if !prusa {
                        let first = shared.entry((file, key)).or_insert_with(|| v.mesh.clone());
                        if !std::sync::Arc::ptr_eq(first, &v.mesh) {
                            v.mesh = first.clone();
                            v.source.mesh_offset = [0.; 3];
                        }
                    }
                    v.transform = t.compose(v.transform);
                    for &(i, slot, text) in &paint {
                        if i < lo || i > hi || text.is_empty() {
                            continue;
                        }
                        let i = i - lo;
                        let a = match slot {
                            0 => &mut v.supported_facets,
                            1 => &mut v.seam_facets,
                            2 => &mut v.mmu_segmentation_facets,
                            3 => &mut v.fuzzy_skin_facets,
                            _ => &mut v.texture_displacement_facets[slot - 4],
                        };
                        if !a.set_triangle_from_string(i, text) {
                            return Err(bad());
                        }
                    }
                    if let Some(s) = part {
                        text_left = text_left.checked_sub(s.range().len()).ok_or_else(bad)?;
                        extras::details(s, v, &parts, &mut budget)?;
                        volume_metadata(s, v, &mut p.substitutions)?;
                    }
                    if v.name.is_empty() {
                        unnamed += 1;
                        text_left = text_left.checked_sub(object_name.len()).ok_or_else(bad)?;
                        v.name = object_name.clone();
                        if unnamed > 1 {
                            v.name += &format!("_{unnamed}")
                        }
                    }
                    if v.source.input_file.is_empty() && v.is_model_part() {
                        v.source.input_file = path.to_string_lossy().into();
                        v.source.object_idx.get_or_insert(index);
                        v.source.volume_idx.get_or_insert(j);
                    }
                }
            }
        }
        for plate in &p.plates {
            for m in &plate.instances {
                if let Some(i) = m.get("object_id").and_then(|id| ids.get(id.as_str()))
                    && let Some(j) = m.get("instance_id").and_then(|j| j.parse::<usize>().ok())
                    && let Some(instance) = p.model.objects[*i].instances.get_mut(j)
                {
                    instance.loaded_id = m.get("identify_id").and_then(|v| v.parse().ok()).filter(|&i| i > 0);
                }
            }
        }
        for obj in &mut p.model.objects {
            if prusa {
                continue;
            }
            if let [v] = obj.volumes.as_mut_slice()
                && let Some(first) = obj.instances.first()
                && !is_approx(first.transform.compose(v.transform).offset(), first.transform.offset())
            {
                for i in &mut obj.instances {
                    let d = i.transform.compose(v.transform).offset();
                    i.transform.set_offset(d)
                }
                v.transform.set_offset([0.; 3])
            }
        }
        if let Some(c) = config {
            for a in children(c, "assemble").flat_map(|a| children(a, "assemble_item")) {
                if let Some(&idx) = ids.get(attr(a, "object_id"))
                    && let Ok(j) = attr(a, "instance_id").parse::<usize>()
                    && let Some(i) = p.model.objects[idx].instances.get_mut(j)
                {
                    i.assemble = Some((
                        matrix(attr(a, "transform"))?,
                        numbers(attr(a, "offset"))?.try_into().map_err(|_| bad())?,
                    ));
                }
            }
        }
        profiles(&parts, &mut p)?;
        extras::load(&parts, &mut p, flags.contains(LoadStrategy::LOAD_CONFIG))?;
        let number =
            |plate: &&Plate| plate.settings.get("plater_id").and_then(|id| id.parse().ok()) == Some(only_plate);
        if let Some(plate) = p.plates.iter().find(number).filter(|_| only_plate <= p.plates.len()) {
            let on_plate = |id: &&str| plate.instances.iter().any(|m| m.get("object_id").is_some_and(|o| o == id));
            let kept: std::collections::BTreeSet<_> =
                ids.iter().filter(|(id, _)| on_plate(id)).map(|(_, i)| *i).collect();
            let mut index = 0..;
            p.model.objects.retain(|_| index.next().is_some_and(|i| kept.contains(&i)));
        }
    }
    p.parts = parts;
    Ok(p)
}
fn option(c: &mut DynamicConfig, k: &str, v: &str, ctx: &mut SubstitutionContext) -> Result<()> {
    c.try_set_deserialize(k, v, ctx).map_err(|_| bad())?;
    Ok(())
}
fn profiles(parts: &BTreeMap<String, Vec<u8>>, p: &mut Project) -> Result<()> {
    if let Some(data) = parts.get(RANGES).or_else(|| parts.get("Metadata/Prusa_Slicer_layer_config_ranges.xml")) {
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
        if let Some(data) = parts
            .get(name)
            .or_else(|| if name == HEIGHTS { parts.get("Metadata/Slic3r_PE_layer_heights_profile.txt") } else { None })
        {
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
