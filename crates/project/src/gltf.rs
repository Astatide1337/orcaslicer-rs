//! Geometry path of AssimpImport.cpp for glTF 2.0 triangle primitives.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value as Json;
use std::{collections::HashMap, rc::Rc};
type Matrix = [[f32; 4]; 4];
const ID: Matrix = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [0., 0., 0., 1.]];

/// An importer diagnostic that the command line records separately from
/// the generic model-load error shown to the user.
#[derive(Debug)]
pub struct GltfDiagnostic(String);

impl std::fmt::Display for GltfDiagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for GltfDiagnostic {}

fn diagnostic(message: String) -> Error {
    Error::new(io::ErrorKind::InvalidData, GltfDiagnostic(message))
}

fn member_error(group: &str, id: usize, obj: &Json, key: &str, expected: &str) -> Error {
    let name = obj["name"].as_str().filter(|n| !n.is_empty()).map_or_else(String::new, |n| format!(" ({n})"));
    diagnostic(format!(r#"Member "{key}" was not of type "{expected}" when reading {group}[{id}]{name}"#))
}

fn index(v: &Json) -> Result<usize> {
    usize::try_from(v.as_u64().ok_or_else(bad)?).map_err(|_| bad())
}
fn offset(v: &Json, key: &str) -> Result<usize> {
    v.get(key).map(index).transpose().map(Option::unwrap_or_default)
}
fn read<const N: usize>(data: &[u8]) -> Result<[u8; N]> {
    data.get(..N).and_then(|s| s.try_into().ok()).ok_or_else(bad)
}
fn chunk<'a>(data: &mut &'a [u8], kind: &[u8]) -> Result<&'a [u8]> {
    let n = u32::from_le_bytes(read(data)?) as usize;
    if data.get(4..8) != Some(kind) || !n.is_multiple_of(4) {
        return Err(bad());
    }
    let (part, tail) = data[8..].split_at_checked(n).ok_or_else(bad)?;
    *data = tail;
    Ok(part)
}
pub(super) fn external(path: &Path, uri: &str, budget: &mut usize) -> Result<Vec<u8>> {
    // Assimp opens the buffer URI as a relative filename, including literal percent signs.
    let name = uri;
    if name.contains([':', '\\']) || Path::new(name).components().any(|p| !matches!(p, std::path::Component::Normal(_)))
    {
        return Err(bad());
    }
    let root = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).canonicalize()?;
    let file = root.join(name).canonicalize()?;
    if !file.starts_with(&root) || !file.is_file() {
        return Err(bad());
    }
    let mut out = vec![];
    // FBX can continue after an unreadable optional image. Charge partial
    // reads and exhaust the allowance on overflow before returning the error.
    let read = std::fs::File::open(file)?.take(*budget as u64 + 1).read_to_end(&mut out);
    let oversized = out.len() > *budget;
    *budget = budget.saturating_sub(out.len());
    read?;
    if oversized {
        return Err(bad());
    }
    Ok(out)
}
fn parse(path: &Path, data: &[u8]) -> Result<(Json, Vec<u8>)> {
    let (json, bin) = if data.starts_with(b"glTF") {
        if data.get(4..8) != Some(&2u32.to_le_bytes()) || u32::from_le_bytes(read(&data[8..])?) as usize != data.len() {
            return Err(bad());
        }
        let mut rest = &data[12..];
        let j = chunk(&mut rest, b"JSON")?;
        (j, Some(chunk(&mut rest, b"BIN\0")?))
    } else {
        (data, None)
    };
    let mut doc: Json = serde_json::from_slice(json).map_err(|_| bad())?;
    if doc["meshes"].as_array().is_some_and(|meshes| meshes.iter().any(has_numbered_sets)) {
        check_set_order(json, &doc)?;
    }
    let buffers = doc["buffers"].as_array().ok_or_else(bad)?;
    if doc["asset"]["version"] != "2.0" || !(1..=1024).contains(&buffers.len()) {
        return Err(bad());
    }
    let mut bytes = Vec::new();
    let mut ranges = vec![];
    let mut budget = 128usize << 20;
    for (i, buffer) in buffers.iter().enumerate() {
        let len = index(&buffer["byteLength"])?;
        if len > budget {
            return Err(bad());
        }
        let raw = if i == 0 && bin.is_some() && buffer.get("uri").is_none() {
            bin.ok_or_else(bad)?.to_vec()
        } else {
            let uri = buffer["uri"].as_str().ok_or_else(bad)?;
            if let Some(encoded) = uri
                .strip_prefix("data:application/octet-stream;base64,")
                .or_else(|| uri.strip_prefix("data:application/gltf-buffer;base64,"))
            {
                STANDARD.decode(encoded).map_err(|_| bad())?
            } else {
                external(path, uri, &mut budget)?
            }
        };
        ranges.push((bytes.len(), len));
        bytes.extend_from_slice(raw.get(..len).ok_or_else(bad)?);
        budget = budget.min((128 << 20) - bytes.len());
    }
    for view in doc["bufferViews"].as_array_mut().ok_or_else(bad)? {
        let &(base, len) = ranges.get(index(&view["buffer"])?).ok_or_else(bad)?;
        let start = offset(view, "byteOffset")?;
        if start > len || index(&view["byteLength"])? > len - start {
            // Assimp loads views on demand. Invalidate this view so a later
            // access fails instead of crossing into another packed buffer.
            *view = Json::Null;
            continue;
        }
        view["byteOffset"] = Json::from(base + start);
        view["buffer"] = Json::from(0);
    }
    Ok((doc, bytes))
}
fn has_numbered_sets(mesh: &Json) -> bool {
    mesh["primitives"].as_array().is_some_and(|primitives| {
        primitives.iter().any(|p| {
            p["attributes"].as_object().is_some_and(|attrs| {
                attrs.keys().any(
                    |k| matches!(k.split_once('_'), Some(("JOINTS" | "WEIGHTS" | "TEXCOORD" | "COLOR", n)) if n != "0"),
                )
            })
        })
    })
}

// glTF2 Mesh::Read requires each numbered set to follow its predecessor in
// file order. serde_json::Value sorts keys. Inspect just the attribute keys
// in a second streaming pass for assets with multiple sets.
fn check_set_order(json: &[u8], doc: &Json) -> Result<()> {
    use serde::{
        Deserialize,
        de::{IgnoredAny, MapAccess, Visitor},
    };
    #[derive(Deserialize)]
    struct Document {
        meshes: Vec<Mesh>,
    }
    #[derive(Deserialize)]
    struct Mesh {
        primitives: Vec<Primitive>,
    }
    #[derive(Deserialize)]
    struct Primitive {
        attributes: Sets,
    }
    struct Sets(bool);
    impl<'de> Deserialize<'de> for Sets {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            d.deserialize_map(Self(true))
        }
    }
    impl<'de> Visitor<'de> for Sets {
        type Value = Self;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("glTF primitive attributes")
        }
        fn visit_map<A: MapAccess<'de>>(mut self, mut attrs: A) -> std::result::Result<Self, A::Error> {
            let mut next = [0usize; 4];
            while let Some((name, _)) = attrs.next_entry::<String, IgnoredAny>()? {
                let Some((kind, n)) = name.split_once('_') else { continue };
                let Some(i) = ["JOINTS", "WEIGHTS", "TEXCOORD", "COLOR"].iter().position(|&k| k == kind) else {
                    continue;
                };
                if n.parse::<usize>().ok() != Some(next[i]) {
                    self.0 = false;
                }
                next[i] += 1;
            }
            Ok(self)
        }
    }
    let ordered: Document = serde_json::from_slice(json).map_err(|_| bad())?;
    // The importer lazily reads only meshes reached from the active scene.
    let invalid: std::collections::HashSet<_> = ordered
        .meshes
        .iter()
        .enumerate()
        .filter(|(_, mesh)| mesh.primitives.iter().any(|p| !p.attributes.0))
        .map(|(i, _)| i)
        .collect();
    if !invalid.is_empty() && world_meshes(doc)?.iter().any(|(mesh, _)| invalid.contains(mesh)) {
        return Err(bad());
    }
    Ok(())
}

fn view_data<'a>(doc: &Json, bin: &'a [u8], source: &Json) -> Result<&'a [u8]> {
    let view = &doc["bufferViews"][index(&source["bufferView"])?];
    if index(&view["buffer"])? != 0 {
        return Err(bad());
    }
    let bytes = bin
        .get(offset(view, "byteOffset")?..)
        .and_then(|s| s.get(..index(&view["byteLength"]).ok()?))
        .ok_or_else(bad)?;
    bytes.get(offset(source, "byteOffset")?..).ok_or_else(bad)
}

fn sparse_data(doc: &Json, bin: &[u8], a: &Json, count: usize, width: usize, budget: &mut usize) -> Result<Vec<u8>> {
    let sparse = &a["sparse"];
    let patches = index(&sparse["count"])?;
    if patches == 0 || patches > count {
        return Err(bad());
    }
    let indices = &sparse["indices"];
    let size = match index(&indices["componentType"])? {
        5121 => 1,
        5123 => 2,
        5125 => 4,
        _ => return Err(bad()),
    };
    let ids = view_data(doc, bin, indices)?.get(..patches * size).ok_or_else(bad)?;
    let values = view_data(doc, bin, &sparse["values"])?.get(..patches * width).ok_or_else(bad)?;
    // Assimp patches a packed copy, or zero-initialized storage without a base view.
    let len = count * width;
    *budget = budget.checked_sub(len).ok_or_else(bad)?;
    let mut data = if a.get("bufferView").is_some() {
        view_data(doc, bin, a)?.get(..len).ok_or_else(bad)?.to_vec()
    } else {
        vec![0; len]
    };
    for (id, value) in ids.chunks_exact(size).zip(values.chunks_exact(width)) {
        let i = unsigned(id)?;
        if i >= count {
            return Err(bad());
        }
        data[i * width..(i + 1) * width].copy_from_slice(value);
    }
    Ok(data)
}
fn unsigned(bytes: &[u8]) -> Result<usize> {
    Ok(match bytes.len() {
        1 => bytes[0] as usize,
        2 => u16::from_le_bytes(read(bytes)?) as usize,
        4 => u32::from_le_bytes(read(bytes)?) as usize,
        _ => return Err(bad()),
    })
}
// A single sparse view may be shared by many nodes. Charge only once.
struct SparseCache {
    remaining: usize,
    entries: HashMap<usize, Rc<Vec<u8>>>,
}
enum Data<'a> {
    View(&'a [u8]),
    Patched(Rc<Vec<u8>>),
}
struct Accessor<'a> {
    bytes: Data<'a>,
    stride: usize,
    count: usize,
    width: usize,
}
impl<'a> Accessor<'a> {
    fn new(doc: &Json, bin: &'a [u8], id: &Json, kind: &str, cache: &mut SparseCache) -> Result<Self> {
        let id = index(id)?;
        let a = &doc["accessors"][id];
        let width = match (kind, a["type"].as_str(), index(&a["componentType"])?) {
            ("VEC2", Some("VEC2"), 5121) => 2,
            ("VEC2", Some("VEC2"), 5123) => 4,
            ("VEC2", Some("VEC2"), 5126) => 8,
            ("VEC3", Some("VEC3"), 5126) => 12,
            ("JOINTS" | "WEIGHTS", Some("VEC4"), 5121) => 4,
            ("JOINTS" | "WEIGHTS", Some("VEC4"), 5123) => 8,
            ("WEIGHTS", Some("VEC4"), 5126) => 16,
            ("MAT4", Some("MAT4"), 5126) => 64,
            ("SCALAR", Some("SCALAR"), 5121) => 1,
            ("SCALAR", Some("SCALAR"), 5123) => 2,
            ("SCALAR", Some("SCALAR"), 5125) => 4,
            _ => return Err(bad()),
        };
        let count = index(&a["count"])?;
        if !(1..=6_000_000).contains(&count) {
            return Err(bad());
        }
        let stride = if let Some(id) = a.get("bufferView") {
            doc["bufferViews"][index(id)?].get("byteStride").map(index).transpose()?.unwrap_or(width)
        } else {
            width
        };
        let bytes = if a.get("sparse").is_some() {
            if stride != width {
                return Err(bad());
            }
            let entry = match cache.entries.entry(id) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(Rc::new(sparse_data(doc, bin, a, count, width, &mut cache.remaining)?))
                }
            };
            Data::Patched(Rc::clone(entry))
        } else {
            let bytes = view_data(doc, bin, a)?;
            if stride < width || bytes.len() < width || count - 1 > (bytes.len() - width) / stride {
                return Err(bad());
            }
            Data::View(bytes)
        };
        Ok(Self { bytes, stride, count, width })
    }
    fn at(&self, i: usize) -> Result<&[u8]> {
        if i >= self.count {
            return Err(bad());
        }
        let data: &[u8] = match &self.bytes {
            Data::View(s) => s,
            Data::Patched(s) => s,
        };
        Ok(&data[i * self.stride..][..self.width])
    }
    fn vertex(&self, i: usize) -> Result<usize> {
        unsigned(self.at(i)?)
    }
}
// PreTransformVertices imports static vertices. The joint transforms and
// weights populate aiBone, which AssimpImport.cpp never applies to the mesh.
fn validate_skin(doc: &Json, bin: &[u8], id: usize, cache: &mut SparseCache) -> Result<()> {
    let skin = &doc["skins"][id];
    let joints = skin["joints"].as_array().ok_or_else(bad)?;
    if joints.is_empty() {
        return Err(bad());
    }
    for node in joints {
        if !doc["nodes"][index(node)?].is_object() {
            return Err(bad());
        }
    }
    if let Some(id) = skin.get("inverseBindMatrices")
        && Accessor::new(doc, bin, id, "MAT4", cache)?.count < joints.len()
    {
        return Err(bad());
    }
    Ok(())
}

fn array<const N: usize>(v: &Json, mut default: [f32; N]) -> Result<[f32; N]> {
    if !v.is_null() {
        let values = v.as_array().filter(|a| a.len() == N).ok_or_else(bad)?;
        for (x, y) in default.iter_mut().zip(values) {
            *x = y.as_f64().ok_or_else(bad)? as f32
        }
    }
    Ok(default)
}
fn transform(node: &Json, parent: Matrix) -> Result<Matrix> {
    let local = if node.get("matrix").is_some() {
        let m = array(&node["matrix"], [0.; 16])?;
        std::array::from_fn(|i| std::array::from_fn(|j| m[j * 4 + i]))
    } else {
        let [x, y, z, w] = array(&node["rotation"], [0., 0., 0., 1.])?;
        let [a, b, c] = array(&node["scale"], [1.; 3])?;
        let [u, v, t] = array(&node["translation"], [0.; 3])?;
        [
            [a * (1. - 2. * (y * y + z * z)), b * 2. * (x * y - z * w), c * 2. * (x * z + y * w), u],
            [a * 2. * (x * y + z * w), b * (1. - 2. * (x * x + z * z)), c * 2. * (y * z - x * w), v],
            [a * 2. * (x * z - y * w), b * 2. * (y * z + x * w), c * (1. - 2. * (x * x + y * y)), t],
            ID[3],
        ]
    };
    Ok(parent.map(|row| {
        std::array::from_fn(|j| {
            row[0] * local[0][j] + row[1] * local[1][j] + row[2] * local[2][j] + row[3] * local[3][j]
        })
    }))
}
// glTF2 Node::Read retrieves child meshes before the parent's mesh.
// PretransformVertices::BuildWCSMeshes visits parents first, assigns the
// first absolute transform to each original mesh, then appends copies only
// for distinct transforms. Orca reads that resulting mesh array in order.
fn world_meshes(doc: &Json) -> Result<Vec<(usize, Matrix)>> {
    use std::collections::HashSet;
    let scene_id = offset(doc, "scene")?;
    let scene = &doc["scenes"][scene_id];
    if scene.get("name").is_some_and(|v| !v.is_string()) {
        return Err(member_error("scenes", scene_id, scene, "name", "string"));
    }
    let roots = scene["nodes"].as_array().ok_or_else(bad)?;
    if roots.len() > 100_000 {
        return Err(bad());
    }
    enum Visit<'a> {
        Enter(&'a Json, Matrix),
        Exit(usize),
    }
    let mut stack: Vec<_> = roots.iter().rev().map(|n| Visit::Enter(n, ID)).collect();
    let mut seen = HashSet::new();
    let mut transforms = HashSet::new();
    let mut first = HashMap::<usize, Option<Matrix>>::new();
    let mut queued = roots.len();
    let mut originals = vec![];
    let mut copies = vec![];
    while let Some(visit) = stack.pop() {
        let (node, m) = match visit {
            Visit::Exit(mesh) => {
                if let Some(m) = first.get_mut(&mesh).and_then(Option::take) {
                    originals.push((mesh, m));
                }
                continue;
            }
            Visit::Enter(id, parent) => {
                let i = index(id)?;
                if !seen.insert(i) || seen.len() > 100_000 {
                    return Err(bad());
                }
                let node = &doc["nodes"][i];
                (node, transform(node, parent)?)
            }
        };
        if let Some(mesh) = node.get("mesh") {
            let mesh = index(mesh)?;
            let bits = m.map(|row| row.map(|v| if v == 0. { 0 } else { v.to_bits() }));
            if transforms.insert((mesh, bits)) {
                if let std::collections::hash_map::Entry::Vacant(e) = first.entry(mesh) {
                    e.insert(Some(m));
                } else {
                    copies.push((mesh, m));
                }
            }
            stack.push(Visit::Exit(mesh));
        }
        if let Some(children) = node["children"].as_array() {
            queued += children.len();
            if queued > 100_000 {
                return Err(bad());
            }
            stack.extend(children.iter().rev().map(|n| Visit::Enter(n, m)));
        }
    }
    originals.extend(copies);
    Ok(originals)
}

// Assimp rejects primitives without a usable face before SortByPType
// removes points and lines. Never read a second endpoint from a short list.
fn has_primitive(mode: usize, positions: usize, ids: Option<&Accessor<'_>>) -> Result<bool> {
    let n = ids.map_or(positions, |a| a.count);
    let valid = |i| ids.map_or(Ok(true), |a| a.vertex(i).map(|j| j < positions));
    for i in 0..n {
        if !valid(i)? {
            continue;
        }
        if mode == 0 {
            return Ok(true);
        }
        if mode == 1 && i % 2 == 1 {
            continue;
        }
        if i + 1 < n && valid(i + 1)? {
            return Ok(true);
        }
        if mode == 2 && n > 1 && i == n - 1 && valid(0)? {
            return Ok(true);
        }
    }
    Ok(false)
}
// LazyDict::Retrieve resolves references from active objects only.
fn referenced<'a>(doc: &'a Json, section: &str, id: usize) -> Result<&'a Json> {
    let values = doc.get(section).ok_or_else(|| diagnostic(format!(r#"GLTF: Missing section "{section}""#)))?;
    let array = values.as_array().ok_or_else(|| diagnostic(format!(r#"GLTF: Field "{section}"  is not an array"#)))?;
    let obj = array.get(id).ok_or_else(|| {
        diagnostic(format!(r#"GLTF: Array index {id} is out of bounds ({}) for "{section}""#, array.len()))
    })?;
    if !obj.is_object() {
        return Err(diagnostic(format!(r#"GLTF: Object at index {id} in array "{section}" is not a JSON object"#)));
    }
    Ok(obj)
}

// Assimp reads image descriptors even for geometry-only imports, but does
// not require external pixels to be available at this point.
fn validate_image(doc: &Json, id: usize, image: &Json) -> Result<()> {
    if let Some(uri) = image.get("uri") {
        return uri.as_str().map(|_| ()).ok_or_else(|| member_error("images", id, image, "uri", "string"));
    }
    let context = || {
        let name = image["name"].as_str().filter(|n| !n.is_empty()).map_or_else(String::new, |n| format!(" ({n})"));
        format!("images[{id}]{name}")
    };
    let view = image.get("bufferView").ok_or_else(|| {
        diagnostic(format!("GLTF2: {} should have either a URI of a bufferView and mimetype", context()))
    })?;
    let view = view
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| member_error("images", id, image, "bufferView", "uint"))?;
    referenced(doc, "bufferViews", view as usize)?;
    if image.get("mimeType").is_some_and(|v| !v.is_string()) {
        return Err(member_error("images", id, image, "mimeType", "string"));
    }
    if image["mimeType"].as_str().is_none_or(str::is_empty) {
        return Err(diagnostic(format!(
            "GLTF2: {} does not have a URI, so it must have a valid bufferView and mimetype",
            context()
        )));
    }
    Ok(())
}

fn image_source(doc: &Json, info: &Json) -> Result<Option<usize>> {
    let Some(id) = info.get("index") else { return Ok(None) };
    let id = index(id)?;
    let texture = referenced(doc, "textures", id)?;
    let mut image = None;
    for (key, section) in [("source", "images"), ("sampler", "samplers")] {
        if let Some(value) = texture.get(key) {
            let target = value
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| member_error("textures", id, texture, key, "uint"))? as usize;
            let obj = referenced(doc, section, target)?;
            if key == "source" {
                validate_image(doc, target, obj)?;
                image = Some(target);
            }
        }
    }
    Ok(image)
}

fn scene_texture(
    doc: &Json,
    img: &Json,
    bin: &[u8],
    path: &Path,
    budget: &mut usize,
) -> Result<Option<super::texture::Texture>> {
    if *budget == 0 {
        return Ok(None);
    }
    let bytes = if let Some(uri) = img["uri"].as_str() {
        if let Some(encoded) =
            uri.strip_prefix("data:image/png;base64,").or_else(|| uri.strip_prefix("data:image/jpeg;base64,"))
        {
            let bytes = STANDARD.decode(encoded).map_err(|_| bad())?;
            *budget = budget.checked_sub(bytes.len()).ok_or_else(bad)?;
            bytes
        } else {
            let Ok(bytes) = external(path, uri, budget) else { return Ok(None) };
            bytes
        }
    } else {
        let view = &doc["bufferViews"][index(&img["bufferView"])?];
        let i = offset(view, "byteOffset")?;
        let len = index(&view["byteLength"])?;
        *budget = budget.checked_sub(len).ok_or_else(bad)?;
        bin.get(i..).and_then(|b| b.get(..len)).ok_or_else(bad)?.to_vec()
    };
    Ok(super::texture::Texture::scene(bytes, budget).ok())
}

// glTF2 Material::Read checks the field types even during geometry-only import.
fn validate_material(doc: &Json, id: usize, transforms: bool) -> Result<()> {
    let mat = referenced(doc, "materials", id)?;
    let invalid = |key, expected| member_error("materials", id, mat, key, expected);
    let pbr = &mat["pbrMetallicRoughness"];
    if mat.get("pbrMetallicRoughness").is_some_and(|v| !v.is_object()) {
        return Err(invalid("pbrMetallicRoughness", "object"));
    }
    for (channel, key) in [("normalTexture", "scale"), ("occlusionTexture", "strength")] {
        if mat[channel].get(key).is_some_and(|v| !v.is_number()) {
            return Err(invalid(key, "number"));
        }
    }
    for info in [
        &pbr["baseColorTexture"],
        &pbr["metallicRoughnessTexture"],
        &mat["normalTexture"],
        &mat["occlusionTexture"],
        &mat["emissiveTexture"],
    ] {
        for key in ["index", "texCoord"] {
            if let Some(v) = info.get(key)
                && v.as_u64().is_none_or(|n| u32::try_from(n).is_err())
            {
                return Err(invalid(key, "uint"));
            }
        }
        if transforms && info["extensions"].get("KHR_texture_transform").is_some_and(|v| !v.is_object()) {
            return Err(invalid("KHR_texture_transform", "object"));
        }
        image_source(doc, info)?;
    }
    Ok(())
}

pub fn load_gltf(path: &Path) -> Result<Model> {
    Ok(read_scene(path, false)?.0)
}
pub(super) fn read_scene(path: &Path, colors: bool) -> Result<(Model, Vec<[u8; 3]>)> {
    let mut samples = vec![];
    let mut textures = std::collections::HashMap::new();
    let mut budget = 128usize << 20;
    let mut data = Vec::new();
    std::fs::File::open(path)?.take((32 << 20) + 1).read_to_end(&mut data)?;
    if data.len() > 32 << 20 {
        return Err(bad());
    }
    let (doc, bin) = parse(path, &data)?;
    let mut sparse = SparseCache { remaining: 128usize << 20, entries: HashMap::new() };
    // Asset::Load retrieves all skins. A node's out-of-range lazy reference
    // evaluates false, while an invalid joint or accessor fails retrieval.
    let skins = doc["skins"].as_array().map_or(0, Vec::len);
    for id in 0..skins {
        validate_skin(&doc, &bin, id, &mut sparse)?;
    }
    let transforms = doc["extensionsUsed"].as_array().is_some_and(|a| a.iter().any(|v| v == "KHR_texture_transform"));
    let mut remap = Vec::<u32>::new();
    let mut checked_meshes = std::collections::HashSet::new();
    let mut vertices = vec![];
    let mut faces = vec![];
    let mut corners_left = 6_000_000usize;
    for (mesh, m) in world_meshes(&doc)? {
        let apply = super::scene_transform(m);
        let [a, b, c, _] = m;
        let mirror = a[0] * (b[1] * c[2] - c[1] * b[2]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
            < 0.;
        let first_instance = checked_meshes.insert(mesh);
        let source = &doc["meshes"][mesh];
        let primitives = source["primitives"]
            .as_array()
            .ok_or_else(|| member_error("meshes", mesh, source, "primitives", "array"))?;
        for (primitive, p) in primitives.iter().enumerate() {
            let mode = p.get("mode").map(index).transpose()?.unwrap_or(4);
            if mode > 6 {
                return Err(bad());
            }
            let pos = Accessor::new(&doc, &bin, &p["attributes"]["POSITION"], "VEC3", &mut sparse)?;
            // Mesh::Read resolves binding references before a node selects a
            // skin. Numbered set order was validated while parsing the source.
            if first_instance {
                if let Some(mat) = p.get("material") {
                    let id = index(mat)?;
                    validate_material(&doc, id, transforms)?;
                }
                let attributes = p["attributes"].as_object().ok_or_else(bad)?;
                for (name, id) in attributes {
                    // Mesh::Read resolves all recognized streams, including
                    // attributes the static geometry path does not sample.
                    let kind = name.split('_').next().unwrap_or_default();
                    if matches!(
                        kind,
                        "POSITION" | "NORMAL" | "TANGENT" | "TEXCOORD" | "COLOR" | "JOINTS" | "JOINTMATRIX" | "WEIGHTS"
                    ) && id.is_u64()
                    {
                        let a = &doc["accessors"][index(id)?];
                        for source in [a, &a["sparse"]["indices"], &a["sparse"]["values"]] {
                            if source.get("bufferView").is_some() {
                                view_data(&doc, &bin, source)?;
                            }
                        }
                    }
                    if matches!(kind, "JOINTS" | "WEIGHTS") {
                        Accessor::new(&doc, &bin, id, kind, &mut sparse)?;
                    }
                }
            }
            // Assimp stores the deltas in aiAnimMesh. Orca imports the base
            // aiMesh even if a mesh or node supplies nonzero default weights.
            if first_instance && let Some(targets) = p.get("targets") {
                for target in targets.as_array().ok_or_else(bad)? {
                    for (semantic, id) in target.as_object().ok_or_else(bad)? {
                        if matches!(semantic.as_str(), "POSITION" | "NORMAL" | "TANGENT") {
                            Accessor::new(&doc, &bin, id, "VEC3", &mut sparse)?;
                        }
                    }
                }
            }
            let ids = p.get("indices").map(|id| Accessor::new(&doc, &bin, id, "SCALAR", &mut sparse)).transpose()?;
            let n = ids.as_ref().map_or(pos.count, |a| a.count);
            let count = match mode {
                0..=3 => 0, // SortByPType discards points and lines.
                4 => n / 3,
                _ => n.saturating_sub(2),
            };
            corners_left = corners_left.checked_sub(n.max(count * 3)).ok_or_else(bad)?;
            if mode < 4 {
                if !has_primitive(mode, pos.count, ids.as_ref())? {
                    return Err(bad());
                }
                continue;
            }
            if count == 0 {
                return Err(bad());
            }
            let mut uv = [[0.; 2]; 3];
            let mut coords = None;
            let mut solid = [255; 3];
            let mut texture = None;
            if colors && let Some(mat) = p.get("material") {
                let pbr = &doc["materials"][index(mat)?]["pbrMetallicRoughness"];
                let base = array(&pbr["baseColorFactor"], [1.; 4])?;
                solid = std::array::from_fn(|i| (255. * base[i]) as u8);
                if let Some(image) = image_source(&doc, &pbr["baseColorTexture"])? {
                    if let std::collections::hash_map::Entry::Vacant(e) = textures.entry(image) {
                        e.insert(scene_texture(&doc, &doc["images"][image], &bin, path, &mut budget)?);
                    }
                    texture = textures.get(&image).and_then(Option::as_ref);
                    coords = p["attributes"]
                        .get("TEXCOORD_0")
                        .map(|id| Accessor::new(&doc, &bin, id, "VEC2", &mut sparse))
                        .transpose()?
                        .filter(|a| a.count == pos.count);
                }
            }
            // glTF2Importer remaps each valid index on first encounter,
            // including indices belonging to faces later dropped as invalid.
            // Entries from previous primitives are always below this base.
            let base = vertices.len();
            if remap.len() < pos.count {
                remap.resize(pos.count, u32::MAX);
            }
            for k in 0..n {
                let j = if let Some(ids) = &ids { ids.vertex(k)? } else { k };
                if j >= pos.count || (remap[j] as usize >= base && remap[j] != u32::MAX) {
                    continue;
                }
                let b = pos.at(j)?;
                let [x, y, z] = [0, 4, 8].map(|k| f32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]));
                let point = apply([x, y, z]);
                if !point.iter().all(|v| v.is_finite()) {
                    return Err(bad());
                }
                remap[j] = vertices.len() as u32;
                vertices.push(point);
            }
            let before = faces.len();
            for i in 0..count {
                let mut tri = match mode {
                    4 => [3 * i, 3 * i + 1, 3 * i + 2],
                    5 if i % 2 == 0 => [i, i + 1, i + 2],
                    5 => [i + 1, i, i + 2],
                    _ => [0, i + 1, i + 2],
                };
                if let Some(accessor) = &ids {
                    for j in &mut tri {
                        *j = accessor.vertex(*j)?;
                    }
                    if tri.iter().any(|&j| j >= pos.count) {
                        continue;
                    }
                }
                for (corner, j) in tri.into_iter().enumerate() {
                    if let Some(attr) = &coords {
                        // Pinned Assimp copies raw UV bytes into a zeroed aiVector3D,
                        // even for normalized integer streams.
                        let mut pair = [0; 8];
                        pair[..attr.width].copy_from_slice(attr.at(j)?);
                        let u = f32::from_le_bytes(read(&pair)?);
                        let v = 1. - f32::from_le_bytes(read(&pair[4..])?);
                        uv[corner] = [u, if data.starts_with(b"glTF") { 1. - v } else { v }];
                    }
                    if colors && corner == 2 {
                        if mirror {
                            uv.swap(0, 2);
                        }
                        samples.push(texture.map_or(solid, |t| t.sample(uv)));
                    }
                }
                let mut face = tri.map(|j| remap[j] as usize);
                if mirror {
                    face.reverse();
                }
                faces.push(face);
            }
            if before == faces.len() {
                let mut name = source["name"]
                    .as_str()
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("meshes[{mesh}]"));
                if primitives.len() > 1 {
                    name.push_str(&format!("-{primitive}"));
                }
                return Err(diagnostic(format!(r#"Mesh "{name}" has no faces"#)));
            }
        }
    }
    if faces.is_empty() {
        return Err(bad());
    }
    Ok((import(path, vertices, faces)?, samples))
}
pub(super) fn import(path: &Path, vertices: Vec<[f32; 3]>, faces: Vec<[usize; 3]>) -> Result<Model> {
    let mut mesh = IndexedTriangleSet::new(vertices, faces).map_err(|_| bad())?;
    mesh.merge_vertices();
    mesh.remove_degenerate_faces();
    mesh.compactify_vertices();
    let mut model = Model::default();
    add_imported_mesh(&mut model, path, None, orca_mesh::TriangleMesh::new(mesh))?;
    Ok(model)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unused_invalid_view_cannot_read_the_next_packed_buffer() {
        let data = serde_json::json!({
            "asset":{"version":"2.0"},
            "buffers":[
                {"byteLength":3,"uri":"data:application/octet-stream;base64,AQID"},
                {"byteLength":3,"uri":"data:application/octet-stream;base64,BAUG"}
            ],
            "bufferViews":[
                {"buffer":0,"byteLength":4},
                {"buffer":1,"byteLength":3}
            ]
        });
        let (doc, bytes) = parse(Path::new("packed.gltf"), &serde_json::to_vec(&data).unwrap()).unwrap();
        assert!(view_data(&doc, &bytes, &serde_json::json!({"bufferView":0})).is_err());
        assert_eq!(view_data(&doc, &bytes, &serde_json::json!({"bufferView":1})).unwrap(), [4, 5, 6]);
    }

    #[test]
    fn oversized_image_consumes_remaining_scene_budget() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/external.gltf");
        let mut budget = 79;
        assert!(external(&path, "mesh data.bin", &mut budget).is_err());
        assert_eq!(budget, 0);
        assert!(external(&path, "indices.bin", &mut budget).is_err());
    }
    #[test]
    fn external_files_stay_in_scene_directory() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/external.gltf");
        let mut budget = 80;
        for name in ["../../Cargo.toml", "/etc/hosts", "file:///etc/hosts", "https://example.org", "..\\Cargo.toml"] {
            assert!(external(&path, name, &mut budget).is_err());
        }
        assert_eq!(external(&path, "mesh data.bin", &mut budget).unwrap().len(), 80);
        assert!(external(&path, "indices.bin", &mut budget).is_err());
    }
}

#[test]
fn shared_sparse_accessors_are_charged_once_and_keep_unset_positions_zero() {
    let doc = serde_json::json!({
        "bufferViews":[{"buffer":0,"byteLength":1},{"buffer":0,"byteOffset":1,"byteLength":12}],
        "accessors":[{"type":"VEC3","componentType":5126,"count":2,"sparse":{
            "count":1,"indices":{"bufferView":0,"componentType":5121},"values":{"bufferView":1}
        }}]
    });
    let data = [1; 13];
    let mut cache = SparseCache { remaining: 24, entries: HashMap::new() };
    for _ in 0..3 {
        let positions = Accessor::new(&doc, &data, &Json::from(0), "VEC3", &mut cache).unwrap();
        assert_eq!(positions.at(0).unwrap(), [0; 12]);
        assert_eq!(positions.at(1).unwrap(), [1; 12]);
        assert_eq!(cache.remaining, 0);
    }
    let mut empty = SparseCache { remaining: 23, entries: HashMap::new() };
    assert!(Accessor::new(&doc, &data, &Json::from(0), "VEC3", &mut empty).is_err());
}

#[test]
fn absent_bind_matrices_need_no_data_but_short_matrices_are_rejected() {
    let mut doc = serde_json::json!({
        "nodes":[{},{}], "skins":[{"joints":[0,1]}],
        "bufferViews":[{"buffer":0,"byteLength":64}],
        "accessors":[{"bufferView":0,"type":"MAT4","count":1,"componentType":5126}]
    });
    let mut cache = SparseCache { remaining: 128, entries: HashMap::new() };
    assert!(validate_skin(&doc, &[], 0, &mut cache).is_ok());
    doc["skins"][0]["inverseBindMatrices"] = Json::from(0);
    assert!(validate_skin(&doc, &[0; 64], 0, &mut cache).is_err());
}
