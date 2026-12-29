//! FBX 7 geometry and OO connections, pre-transformed in scene order.
use super::*;
mod binary;
use std::collections::{HashMap, HashSet};
enum Field {
    Int(i64),
    Float(f32),
    Text(String),
    Positions(Vec<f32>),
    Indices(Vec<i32>),
    None,
}
impl Field {
    fn int(&self) -> Result<i64> {
        if let Self::Int(i) = self { Ok(*i) } else { Err(bad()) }
    }
    fn num(&self) -> Result<f32> {
        match self {
            Self::Int(i) => Ok(*i as f32),
            Self::Float(x) => Ok(*x),
            _ => Err(bad()),
        }
    }
    fn text(&self) -> Result<&str> {
        if let Self::Text(s) = self { Ok(s) } else { Err(bad()) }
    }
}
struct Node {
    name: String,
    fields: Vec<Field>,
    children: Vec<Node>,
}
impl Node {
    fn field(&self, k: usize) -> Result<&Field> {
        self.fields.get(k).ok_or_else(bad)
    }
    fn child(&self, name: &str) -> Result<&Node> {
        self.children.iter().find(|c| c.name == name).ok_or_else(bad)
    }
}
fn ascii(data: &str) -> Result<Vec<Node>> {
    let mut stack = vec![Node { name: String::new(), fields: vec![], children: vec![] }];
    for (i, l) in data.lines().enumerate() {
        if i > 500000 || stack.len() > 64 {
            return Err(bad());
        }
        let line = l.trim();
        if line.starts_with(';') || line.is_empty() {
            continue;
        }
        if line == "}" {
            let node = stack.pop().ok_or_else(bad)?;
            stack.last_mut().ok_or_else(bad)?.children.push(node);
            continue;
        }
        let (key, values) = line.split_once(':').ok_or_else(bad)?;
        let values = values.trim_end_matches('{').trim();
        let parent = stack.last_mut().ok_or_else(bad)?;
        if key == "a" {
            let n = usize::try_from(parent.field(0)?.int()?).map_err(|_| bad())?;
            let items = values.split(',').map(str::trim);
            if n > 6000000 || items.clone().count() != n {
                return Err(bad());
            }
            parent.fields = vec![match parent.name.as_str() {
                "Vertices" | "UV" => Field::Positions(items.map(scalar).collect::<Result<_>>()?),
                "PolygonVertexIndex" | "UVIndex" | "Materials" => {
                    Field::Indices(items.map(|s| s.parse().map_err(|_| bad())).collect::<Result<_>>()?)
                }
                _ => Field::None,
            }];
            continue;
        }
        let mut fields = Vec::new();
        if !values.is_empty() {
            for v in values.split(',').map(str::trim) {
                if fields.len() >= 128 {
                    return Err(bad());
                }
                fields.push(if v.starts_with('"') {
                    Field::Text(v.trim_matches('"').to_owned())
                } else if let Ok(i) = v.trim_start_matches('*').parse::<i64>() {
                    Field::Int(i)
                } else {
                    Field::Float(scalar(v)?)
                });
            }
        }
        let node = Node { name: key.to_owned(), fields, children: vec![] };
        if line.ends_with('{') {
            stack.push(node)
        } else {
            parent.children.push(node);
        }
    }
    if stack.len() != 1 {
        return Err(bad());
    }
    let root = stack.pop().ok_or_else(bad)?;
    if root.child("FBXHeaderExtension")?.child("FBXVersion")?.field(0)?.int()? / 1000 != 7 {
        return Err(bad());
    }
    Ok(root.children)
}
type Matrix = [[f32; 4]; 4];
const ID: Matrix = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.], [0., 0., 0., 1.]];
fn mul(a: Matrix, b: Matrix) -> Matrix {
    a.map(|row| std::array::from_fn(|i| row[0] * b[0][i] + row[1] * b[1][i] + row[2] * b[2][i] + row[3] * b[3][i]))
}
fn local(node: &Node) -> Result<Matrix> {
    let mut pos = [0.; 3];
    let mut scale = [1.; 3];
    let mut rot = [0.; 3];
    if let Ok(props) = node.child("Properties70") {
        for p in &props.children {
            if p.name != "P" {
                continue;
            }
            let dest = match p.field(0)?.text()? {
                "Lcl Translation" => &mut pos,
                "Lcl Scaling" => &mut scale,
                "Lcl Rotation" => &mut rot,
                "RotationOrder" if p.field(4)?.int()? != 0 => return Err(bad()),
                "PreRotation"
                | "PostRotation"
                | "GeometricRotation"
                | "GeometricScaling"
                | "GeometricTranslation"
                | "RotationPivot"
                | "ScalingPivot" => return Err(bad()),
                _ => continue,
            };
            *dest = [p.field(4)?.num()?, p.field(5)?.num()?, p.field(6)?.num()?];
        }
    }
    let mut m = ID;
    for i in 0..3 {
        m[i][i] = scale[i];
    }
    for (i, r) in rot.into_iter().enumerate() {
        let (s, c) = r.to_radians().sin_cos();
        let mut a = ID;
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        a[j][j] = c;
        a[j][k] = -s;
        a[k][j] = s;
        a[k][k] = c;
        m = mul(a, m);
    }
    for i in 0..3 {
        m[i][3] = pos[i];
    }
    Ok(m)
}
pub fn load_fbx(path: &Path) -> Result<Model> {
    Ok(read_scene(path, false)?.0)
}
pub(super) fn read_scene(path: &Path, colors: bool) -> Result<(Model, Vec<[u8; 3]>)> {
    let mut samples = vec![];
    let mut budget = 128usize << 20;
    let mut images = HashMap::new();
    let mut data = vec![];
    std::fs::File::open(path)?.take((64 << 20) + 1).read_to_end(&mut data)?;
    if data.len() > 64 << 20 {
        return Err(bad());
    }
    let children = if data.starts_with(binary::MAGIC) {
        binary::parse(&data)?
    } else {
        ascii(std::str::from_utf8(&data).map_err(|_| bad())?)?
    };
    let root = Node { name: String::new(), fields: vec![], children };
    let mut objects = HashMap::new();
    for o in &root.child("Objects")?.children {
        if o.name == "Deformer" {
            return Err(bad());
        }
        if matches!(o.name.as_str(), "Geometry" | "Model" | "Material" | "Texture") {
            let id = o.field(0)?.int()?;
            if id == 0 || objects.insert(id, o).is_some() {
                return Err(bad());
            }
        }
    }
    let mut diffuse = HashMap::new();
    let mut links = HashMap::<i64, Vec<i64>>::new();
    for c in &root.child("Connections")?.children {
        if c.name == "C" && c.field(0)?.text()? == "OP" && matches!(c.field(3)?.text()?, "DiffuseColor" | "Diffuse") {
            diffuse.insert(c.field(2)?.int()?, c.field(1)?.int()?);
        }
        if c.name == "C" && c.field(0)?.text()? == "OO" {
            links.entry(c.field(2)?.int()?).or_default().push(c.field(1)?.int()?);
        }
    }
    let mut stack = vec![(0, ID)];
    let mut seen = HashSet::new();
    let mut vertices = vec![];
    let mut faces = vec![];
    while let Some((id, m)) = stack.pop() {
        if !seen.insert(id) {
            return Err(bad());
        }
        let Some(children) = links.get(&id) else { continue };
        for child in children.iter().rev() {
            let Some(node) = objects.get(child) else {
                continue;
            };
            if node.name == "Model" {
                stack.push((*child, mul(m, local(node)?)));
            }
        }
        let mut materials = vec![];
        for (&mat, material) in
            children.iter().filter_map(|i| objects.get(i).filter(|o| o.name == "Material").map(|o| (i, *o)))
        {
            let mut solid = [204; 3];
            if let Ok(props) = material.child("Properties70") {
                for p in &props.children {
                    if p.name == "P" && matches!(p.field(0)?.text()?, "DiffuseColor" | "Diffuse") {
                        for (k, c) in solid.iter_mut().enumerate() {
                            *c = (p.field(4 + k)?.num()? * 255.) as u8;
                        }
                    }
                }
            }
            let texture = diffuse.get(&mat).copied();
            if colors
                && let Some(tex) = texture
                && let std::collections::hash_map::Entry::Vacant(e) = images.entry(tex)
            {
                let file = objects.get(&tex).ok_or_else(bad)?.child("RelativeFilename")?.field(0)?.text()?;
                let raw = super::gltf::external(path, file, &mut budget)?;
                e.insert(super::texture::Texture::scene(raw, &mut budget)?);
            }
            materials.push((solid, texture));
        }
        if materials.is_empty() {
            materials.push(([204; 3], None));
        }
        for child in children {
            let Some(geo) = objects.get(child) else {
                continue;
            };
            if geo.name != "Geometry" {
                continue;
            }
            if geo.field(2)?.text()? != "Mesh" {
                return Err(bad());
            }
            let Field::Positions(pts) = geo.child("Vertices")?.field(0)? else { return Err(bad()) };
            let Field::Indices(indices) = geo.child("PolygonVertexIndex")?.field(0)? else { return Err(bad()) };
            if !pts.len().is_multiple_of(3)
                || !indices.len().is_multiple_of(3)
                || vertices.len() + indices.len() > 6_000_000
            {
                return Err(bad());
            }
            let [a, b, c, _] = m;
            let mirror = a[0] * (b[1] * c[2] - c[1] * b[2]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0])
                < 0.;
            let mut uv = [[0.; 2]; 3];
            let layer = geo.child("LayerElementUV").ok();
            // Assimp splits each geometry by material in order of first
            // appearance. UVs remain indexed by the original polygon corner.
            let assignments =
                match geo.child("LayerElementMaterial").and_then(|n| n.child("Materials")).and_then(|m| m.field(0)) {
                    Ok(Field::Indices(ids)) if ids.len() == 1 || ids.len() == indices.len() / 3 => ids.as_slice(),
                    Ok(_) => return Err(bad()),
                    Err(_) => &[0][..],
                };
            let mut group_ids = HashMap::new();
            let mut groups: Vec<(usize, Vec<usize>)> = vec![];
            for face in 0..indices.len() / 3 {
                let mat =
                    usize::try_from(assignments[if assignments.len() == 1 { 0 } else { face }]).map_err(|_| bad())?;
                if mat >= materials.len() {
                    return Err(bad());
                }
                let index = *group_ids.entry(mat).or_insert_with(|| {
                    groups.push((mat, vec![]));
                    groups.len() - 1
                });
                groups[index].1.push(face);
            }
            for (mat, polygons) in groups {
                let (solid, tex) = materials[mat];
                let texture = tex.and_then(|i| images.get(&i));
                for j in polygons.into_iter().flat_map(|i| 3 * i..3 * i + 3) {
                    let index = indices[j];
                    if (j % 3 == 2) != (index < 0) {
                        return Err(bad());
                    }
                    let k = usize::try_from(if index < 0 { !index } else { index })
                        .map_err(|_| bad())?
                        .checked_mul(3)
                        .ok_or_else(bad)?;
                    if texture.is_some()
                        && let Some(layer) = layer
                    {
                        let Field::Positions(coords) = layer.child("UV")?.field(0)? else { return Err(bad()) };
                        let vi = match layer.child("UVIndex").and_then(|n| n.field(0)) {
                            Ok(Field::Indices(idx)) => {
                                usize::try_from(*idx.get(j).ok_or_else(bad)?).map_err(|_| bad())?
                            }
                            _ => j,
                        };
                        let pair = coords
                            .get(vi.checked_mul(2).ok_or_else(bad)?..)
                            .and_then(|p| p.get(..2))
                            .ok_or_else(bad)?;
                        uv[j % 3] = [pair[0], 1. - pair[1]];
                    }
                    if colors && j % 3 == 2 {
                        if mirror {
                            uv.swap(0, 2);
                        }
                        samples.push(texture.map_or(solid, |t| t.sample(uv)));
                    }
                    let p = pts.get(k..).and_then(|s| s.get(..3)).ok_or_else(bad)?;
                    let v: [f32; 3] =
                        std::array::from_fn(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3]);
                    if !v.iter().all(|x| x.is_finite()) {
                        return Err(bad());
                    }
                    let i = vertices.len();
                    vertices.push(v);
                    if j % 3 == 2 {
                        faces.push(if mirror { [i, i - 1, i - 2] } else { [i - 2, i - 1, i] });
                    }
                }
            }
        }
    }
    if faces.is_empty() {
        return Err(bad());
    }
    Ok((super::gltf::import(path, vertices, faces)?, samples))
}
// Assimp fast_atoreal_move rounds the integral and fractional parts separately.
fn scalar(s: &str) -> Result<f32> {
    let (s, exp) = match s.split_once(['e', 'E']) {
        None => (s, 0),
        Some((s, e)) => (s, e.parse::<i32>().map_err(|_| bad())?),
    };
    let neg = s.starts_with('-');
    let s = s.strip_prefix(['-', '+']).unwrap_or(s);
    let (whole, fraction) = s.split_once('.').unwrap_or((s, ""));
    if s.is_empty() || s == "." || !fraction.bytes().all(|v| v.is_ascii_digit()) {
        return Err(bad());
    }
    let integral = if whole.is_empty() { 0. } else { whole.parse::<u64>().map_err(|_| bad())? as f32 };
    let n = fraction.len().min(15);
    let frac =
        if n == 0 { 0. } else { fraction[..n].parse::<u64>().map_err(|_| bad())? as f64 * 10f64.powi(-(n as i32)) };
    let x = (integral + frac as f32) * 10f32.powf(exp as f32);
    if !x.is_finite() {
        return Err(bad());
    }
    Ok(if neg { -x } else { x })
}
