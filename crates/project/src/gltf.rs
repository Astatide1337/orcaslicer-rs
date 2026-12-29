//! Geometry path of AssimpImport.cpp for embedded glTF 2.0 triangle primitives.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value as Json;
type Matrix = [[f32; 4]; 4];
const ID: Matrix = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [0., 0., 0., 1.]];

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
fn parse(data: &[u8]) -> Result<(Json, Vec<u8>)> {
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
    let doc: Json = serde_json::from_slice(json).map_err(|_| bad())?;
    if doc["asset"]["version"] != "2.0" || doc["buffers"].as_array().is_none_or(|v| v.len() != 1) {
        return Err(bad());
    }
    let buffer = &doc["buffers"][0];
    let mut bytes = match bin {
        Some(b) => b.to_vec(),
        None => {
            let uri = buffer["uri"].as_str().ok_or_else(bad)?;
            let encoded = uri
                .strip_prefix("data:application/octet-stream;base64,")
                .or_else(|| uri.strip_prefix("data:application/gltf-buffer;base64,"))
                .ok_or_else(bad)?;
            STANDARD.decode(encoded).map_err(|_| bad())?
        }
    };
    let len = index(&buffer["byteLength"])?;
    if len > bytes.len() {
        return Err(bad());
    }
    bytes.truncate(len);
    Ok((doc, bytes))
}
struct Accessor<'a> {
    bytes: &'a [u8],
    stride: usize,
    count: usize,
    width: usize,
}
impl<'a> Accessor<'a> {
    fn new(doc: &Json, bin: &'a [u8], id: &Json, position: bool) -> Result<Self> {
        let a = &doc["accessors"][index(id)?];
        let view = &doc["bufferViews"][index(&a["bufferView"])?];
        if a.get("sparse").is_some() || index(&view["buffer"])? != 0 {
            return Err(bad());
        }
        let width = match (position, a["type"].as_str(), index(&a["componentType"])?) {
            (true, Some("VEC3"), 5126) => 12,
            (false, Some("SCALAR"), 5121) => 1,
            (false, Some("SCALAR"), 5123) => 2,
            (false, Some("SCALAR"), 5125) => 4,
            _ => return Err(bad()),
        };
        let bytes = bin
            .get(offset(view, "byteOffset")?..)
            .and_then(|s| s.get(..index(&view["byteLength"]).ok()?))
            .ok_or_else(bad)?;
        let bytes = bytes.get(offset(a, "byteOffset")?..).ok_or_else(bad)?;
        let stride = view.get("byteStride").map(index).transpose()?.unwrap_or(width);
        let count = index(&a["count"])?;
        if stride < width
            || count == 0
            || count > 6_000_000
            || bytes.len() < width
            || count - 1 > (bytes.len() - width) / stride
        {
            return Err(bad());
        }
        Ok(Self { bytes, stride, count, width })
    }
    fn at(&self, i: usize) -> Result<&'a [u8]> {
        if i >= self.count {
            return Err(bad());
        }
        Ok(&self.bytes[i * self.stride..][..self.width])
    }
    fn vertex(&self, i: usize) -> Result<usize> {
        let b = self.at(i)?;
        Ok(match self.width {
            1 => b[0] as usize,
            2 => u16::from_le_bytes(read(b)?) as usize,
            _ => u32::from_le_bytes(read(b)?) as usize,
        })
    }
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
/// Read a single embedded buffer. External resources, skins, morphs and materials are excluded.
pub fn load_gltf(path: &Path) -> Result<Model> {
    let mut data = Vec::new();
    std::fs::File::open(path)?.take((32 << 20) + 1).read_to_end(&mut data)?;
    if data.len() > 32 << 20 {
        return Err(bad());
    }
    let (doc, bin) = parse(&data)?;
    let roots = doc["scenes"][offset(&doc, "scene")?]["nodes"].as_array().ok_or_else(bad)?;
    if roots.len() > 100_000 {
        return Err(bad());
    }
    let mut stack: Vec<_> = roots.iter().rev().map(|n| (n, ID)).collect();
    let mut seen = std::collections::HashSet::new();
    let mut vertices = vec![];
    let mut faces = vec![];
    while let Some((id, parent)) = stack.pop() {
        let i = index(id)?;
        if !seen.insert(i) || seen.len() > 100000 {
            return Err(bad());
        }
        let node = &doc["nodes"][i];
        let m = transform(node, parent)?;
        let [a, b, c, _] = m;
        let mirror = a[0] * (b[1] * c[2] - c[1] * b[2]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
            < 0.;
        if let Some(children) = node["children"].as_array() {
            if children.len() + stack.len() > 100000 {
                return Err(bad());
            }
            stack.extend(children.iter().rev().map(|n| (n, m)))
        }
        let Some(mesh) = node.get("mesh") else {
            continue;
        };
        if node.get("skin").is_some() {
            return Err(bad());
        }
        for p in doc["meshes"][index(mesh)?]["primitives"].as_array().ok_or_else(bad)? {
            if p.get("mode").is_some_and(|mode| mode != 4) || p.get("targets").is_some() {
                return Err(bad());
            }
            let pos = Accessor::new(&doc, &bin, &p["attributes"]["POSITION"], true)?;
            let ids = p.get("indices").map(|id| Accessor::new(&doc, &bin, id, false)).transpose()?;
            let n = ids.as_ref().map_or(pos.count, |a| a.count);
            if !n.is_multiple_of(3) || vertices.len() + n > 6_000_000 {
                return Err(bad());
            }
            for j in 0..n {
                let b = pos.at(match &ids {
                    None => j,
                    Some(a) => a.vertex(j)?,
                })?;
                let [x, y, z] = [0, 4, 8].map(|k| f32::from_le_bytes([b[k], b[k + 1], b[k + 2], b[k + 3]]));
                let point = std::array::from_fn(|k| m[k][0] * x + m[k][1] * y + m[k][2] * z + m[k][3]);
                if !point.iter().all(|v| v.is_finite()) {
                    return Err(bad());
                }
                let k = vertices.len();
                vertices.push(point);
                if j % 3 == 2 {
                    faces.push(if mirror { [k, k - 1, k - 2] } else { [k - 2, k - 1, k] })
                }
            }
        }
    }
    import(path, vertices, faces)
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
