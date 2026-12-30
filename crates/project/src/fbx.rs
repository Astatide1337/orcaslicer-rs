//! FBX 7 geometry and OO connections, pre-transformed in scene order.
use super::*;
mod binary;
mod polygon;
use std::collections::{HashMap, HashSet};
enum Field {
    Int(i64),
    Float(f32),
    Text(String),
    Content(Vec<u8>),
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
    let mut continuation = String::new();
    for (i, l) in data.lines().enumerate() {
        if i > 500000 || stack.len() > 64 {
            return Err(bad());
        }
        let line = l.trim();
        if line.starts_with(';') || line.is_empty() {
            continue;
        }
        // FBX SDK wraps long numeric arrays after commas. Keep the
        // physical line limit and don't allocate for ordinary lines.
        if line.ends_with(',') {
            continuation.push_str(line);
            continue;
        }
        let joined;
        let line = if continuation.is_empty() {
            line
        } else {
            continuation.push_str(line);
            joined = std::mem::take(&mut continuation);
            &joined
        };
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
        if key == "Content" {
            use base64::{Engine, engine::general_purpose::STANDARD};
            // Video::Content may be a sequence of quoted base64 fragments.
            // Each token is padded independently before the next one begins.
            let mut raw = Vec::new();
            if values.split(',').all(|v| STANDARD.decode_vec(v.trim().trim_matches('"'), &mut raw).is_ok())
                && !raw.is_empty()
            {
                fields.push(Field::Content(raw));
            }
        } else if !values.is_empty() && key != "Shading" {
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
    if stack.len() != 1 || !continuation.is_empty() {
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
fn nonzero(v: [f32; 3]) -> bool {
    v.iter().map(|x| x * x).sum::<f32>() > f32::EPSILON
}
fn translate(m: Matrix, v: [f32; 3]) -> Matrix {
    if !nonzero(v) {
        return m;
    }
    let mut t = ID;
    for i in 0..3 {
        t[i][3] = v[i];
    }
    mul(m, t)
}
fn rotation(rot: [f32; 3], order: i64) -> Result<Matrix> {
    // FBXConverter::GetRotationMatrix multiplies the axes in reverse
    // Euler order, then applies the scale to the completed rotation.
    let axes = match order {
        0 => [2, 1, 0],
        1 => [1, 2, 0],
        2 => [0, 2, 1],
        3 => [2, 0, 1],
        4 => [1, 0, 2],
        5 => [0, 1, 2],
        // Assimp logs unsupported spherical rotation and returns identity.
        6 => return Ok(ID),
        _ => return Err(bad()),
    };
    let mut rotation = ID;
    if nonzero(rot) {
        for i in axes {
            let angle = rot[i].to_radians();
            if angle.abs() <= f32::EPSILON {
                continue;
            }
            let (s, c) = angle.sin_cos();
            let mut a = ID;
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            a[j][j] = c;
            a[j][k] = -s;
            a[k][j] = s;
            a[k][k] = c;
            rotation = mul(rotation, a);
        }
    }
    Ok(rotation)
}

// Assimp inverts PostRotation with cofactors. A transpose differs in the
// last bits after rounding. Keep its determinant term order for the 3x3 block.
fn inverse_rotation(m: Matrix) -> Matrix {
    let [[a, b, c, _], [d, e, f, _], [g, h, i, _], _] = m;
    let k = 1.0 / (a * e * i - a * f * h + b * f * g - b * d * i + c * d * h - c * e * g);
    [
        [k * (e * i - f * h), k * (c * h - b * i), k * (b * f - c * e), 0.],
        [k * (f * g - d * i), k * (a * i - c * g), k * (c * d - a * f), 0.],
        [k * (d * h - e * g), k * (b * g - a * h), k * (a * e - b * d), 0.],
        // The reciprocal determinant and this cofactor round separately.
        [0., 0., 0., k * (a * (e * i - f * h) + b * (f * g - d * i) + c * (d * h - e * g))],
    ]
}
struct Transform {
    mesh: Matrix,
    children: Matrix,
}
fn scaled(m: Matrix, factors: [f32; 3]) -> Matrix {
    let mut scale = ID;
    for i in 0..3 {
        scale[i][i] = factors[i];
    }
    mul(m, scale)
}
fn transform(parent: Matrix, node: &Node) -> Result<Transform> {
    let mut geo_translation = [0.; 3];
    let mut geo_rotation = [0.; 3];
    let mut geo_scale = [1.; 3];
    let mut rotation_offset = [0.; 3];
    let mut rotation_pivot = [0.; 3];
    let mut scaling_offset = [0.; 3];
    let mut scaling_pivot = [0.; 3];
    let mut pos = [0.; 3];
    let mut scale = [1.; 3];
    let mut rot = [0.; 3];
    let mut pre = [0.; 3];
    let mut post = [0.; 3];
    let mut order = 0;
    if let Ok(props) = node.child("Properties70") {
        for p in &props.children {
            if p.name != "P" {
                continue;
            }
            let dest = match p.field(0)?.text()? {
                "Lcl Translation" => &mut pos,
                "Lcl Scaling" => &mut scale,
                "Lcl Rotation" => &mut rot,
                "RotationOrder" => {
                    order = p.field(4)?.int()?;
                    continue;
                }
                "PreRotation" => &mut pre,
                "PostRotation" => &mut post,
                "GeometricRotation" => &mut geo_rotation,
                "GeometricScaling" => &mut geo_scale,
                "GeometricTranslation" => &mut geo_translation,
                "RotationOffset" => &mut rotation_offset,
                "RotationPivot" => &mut rotation_pivot,
                "ScalingOffset" => &mut scaling_offset,
                "ScalingPivot" => &mut scaling_pivot,
                _ => continue,
            };
            *dest = [p.field(4)?.num()?, p.field(5)?.num()?, p.field(6)?.num()?];
        }
    }
    // Assimp preserves pivot chains as separate nodes. In that case the
    // parent is multiplied before each component, which changes f32 rounding.
    let geo_scaled = nonzero(geo_scale.map(|x| x - 1.));
    let chain = geo_scaled
        || [geo_translation, geo_rotation, pre, post, rotation_offset, rotation_pivot, scaling_offset, scaling_pivot]
            .into_iter()
            .any(nonzero);
    let mut m = translate(if chain { parent } else { ID }, pos);
    m = translate(m, rotation_offset);
    m = translate(m, rotation_pivot);
    if nonzero(pre) {
        m = mul(m, rotation(pre, 0)?);
    }
    m = mul(m, rotation(rot, order)?);
    if nonzero(post) {
        m = mul(m, inverse_rotation(rotation(post, 0)?));
    }
    m = translate(m, rotation_pivot.map(|x| -x));
    m = translate(m, scaling_offset);
    m = translate(m, scaling_pivot);
    if nonzero(scale.map(|x| x - 1.)) {
        m = scaled(m, scale);
    }
    m = translate(m, scaling_pivot.map(|x| -x));
    if !chain {
        m = mul(parent, m);
    }
    // Geometric transforms affect the attached geometry only. Preserve
    // the f32 rounding of Assimp's inverse nodes before descending.
    m = translate(m, geo_translation);
    let r = rotation(geo_rotation, order)?;
    if nonzero(geo_rotation) {
        m = mul(m, r);
    }
    if geo_scaled {
        m = scaled(m, geo_scale);
    }
    let mesh = m;
    if geo_scaled && geo_scale.iter().all(|x| x.abs() > f32::EPSILON) {
        m = scaled(m, geo_scale.map(f32::recip));
    }
    if nonzero(geo_rotation) {
        m = mul(m, inverse_rotation(r));
    }
    let children = translate(m, geo_translation.map(|x| -x));
    Ok(Transform { mesh, children })
}
pub fn load_fbx(path: &Path) -> Result<Model> {
    Ok(read_scene(path, false, None)?.0)
}
pub(super) fn read_scene(
    path: &Path,
    colors: bool,
    preview: Option<&mut super::TextureSet>,
) -> Result<(Model, Vec<[u8; 3]>)> {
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
    import_scene(path, colors, children, preview)
}
// FBXConverter::correctRootTransform stores right, up and forward as rows.
// UnitScaleFactor is float metadata, so Assimp's Get<double> leaves scale at 1.
fn scene_axes(root: &Node) -> Result<Matrix> {
    let Ok(props) = root.child("GlobalSettings").and_then(|g| g.child("Properties70")) else {
        return Ok(ID);
    };
    let mut axes = [0, 1, 2];
    let mut signs = [1.; 3];
    let mut assigned = HashSet::new();
    for p in props.children.iter().filter(|p| p.name == "P") {
        let key = p.field(0)?.text()?;
        let name = key.strip_suffix("Sign").unwrap_or(key);
        if let Some(i) = ["CoordAxis", "UpAxis", "FrontAxis"].iter().position(|&a| a == name) {
            // PropertyTable retains the first entry with a given name.
            if !assigned.insert(key) {
                continue;
            }
            if name == key {
                axes[i] = usize::try_from(p.field(4)?.int()?).map_err(|_| bad())?;
            } else {
                signs[i] = p.field(4)?.int()? as f32;
            }
        }
    }
    let mut m = [[0.; 4]; 4];
    for i in 0..3 {
        *m[i][..3].get_mut(axes[i]).ok_or_else(bad)? = signs[i];
    }
    m[3][3] = 1.;
    Ok(m)
}

#[derive(Clone, Copy, Default)]
struct Diffuse {
    color: Option<[f32; 3]>,
    factor: Option<f32>,
}

impl Diffuse {
    fn read(node: &Node) -> Result<Self> {
        let mut result = Self::default();
        if let Ok(props) = node.child("Properties70") {
            for p in props.children.iter().filter(|p| p.name == "P") {
                match p.field(0)?.text()? {
                    "DiffuseColor" if result.color.is_none() => {
                        result.color = Some([p.field(4)?.num()?, p.field(5)?.num()?, p.field(6)?.num()?]);
                    }
                    "DiffuseFactor" if result.factor.is_none() => result.factor = Some(p.field(4)?.num()?),
                    _ => {}
                }
            }
        }
        Ok(result)
    }

    fn templates(root: &Node) -> Result<HashMap<&str, Self>> {
        let mut templates = HashMap::new();
        if let Ok(defs) = root.child("Definitions") {
            for kind in defs.children.iter().filter(|n| n.name == "ObjectType") {
                if kind.field(0)?.text()? != "Material" {
                    continue;
                }
                for t in kind.children.iter().filter(|n| n.name == "PropertyTemplate") {
                    let key = match t.field(0)?.text()? {
                        "FbxSurfacePhong" => "phong",
                        "FbxSurfaceLambert" => "lambert",
                        _ => continue,
                    };
                    templates.insert(key, Self::read(t)?);
                }
            }
        }
        Ok(templates)
    }

    fn resolve(material: &Node, templates: &HashMap<&str, Self>) -> Result<[u8; 3]> {
        let local = Self::read(material)?;
        let shading = material.child("ShadingModel").and_then(|s| s.field(0)?.text()).unwrap_or("phong");
        let base = templates.get(shading.to_ascii_lowercase().as_str()).copied().unwrap_or_default();
        // The two properties inherit independently. A material without a
        // color is white, unlike the default gray for unassigned geometry.
        let factor = local.factor.or(base.factor).unwrap_or(1.);
        Ok(local.color.or(base.color).map_or([255; 3], |rgb| rgb.map(|v| (v * factor * 255.) as u8)))
    }
}

fn import_scene(
    path: &Path,
    colors: bool,
    children: Vec<Node>,
    mut preview: Option<&mut super::TextureSet>,
) -> Result<(Model, Vec<[u8; 3]>)> {
    let mut samples = vec![];
    let mut budget = 128usize << 20;
    let mut images = HashMap::new();
    let root = Node { name: String::new(), fields: vec![], children };
    let templates = Diffuse::templates(&root)?;
    let mut objects = HashMap::new();
    for o in &root.child("Objects")?.children {
        // FBXConverter stores bone weights and shape deltas apart from the
        // base mesh. Static import never poses a skeleton or applies morphs.
        if matches!(o.name.as_str(), "Geometry" | "Model" | "Material" | "Texture" | "Video") {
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
    let axes = scene_axes(&root)?;
    let mut stack = vec![(0, Transform { mesh: axes, children: axes })];
    let mut seen = HashSet::new();
    let mut corners_left = 6_000_000usize;
    // Bound the total quadratic ear search across all meshes in one file.
    let mut ear_budget = 64_000_000usize;
    let mut vertices = vec![];
    let mut faces = vec![];
    let mut owners = HashMap::new();
    let mut placements = HashSet::new();
    let mut originals = vec![];
    let mut copies = vec![];
    while let Some((id, Transform { mesh: m, children: parent })) = stack.pop() {
        if !seen.insert(id) {
            return Err(bad());
        }
        let Some(children) = links.get(&id) else { continue };
        for child in children.iter().rev() {
            let Some(node) = objects.get(child) else {
                continue;
            };
            if node.name == "Model" {
                stack.push((*child, transform(parent, node)?));
            }
        }
        // FBXConverter::ConvertMesh caches by geometry, including the
        // first model's material bindings. BuildWCSMeshes appends transformed
        // copies only after all original meshes, in depth-first visit order.
        let bits = m.map(|row| row.map(|v| if v == 0. { 0 } else { v.to_bits() }));
        for child in children {
            let Some(&geo) = objects.get(child) else { continue };
            if geo.name != "Geometry" {
                continue;
            }
            // Charge every input link, even for discarded lines or repeated placements.
            let Field::Indices(indices) = geo.child("PolygonVertexIndex")?.field(0)? else { return Err(bad()) };
            corners_left = corners_left.checked_sub(indices.len()).ok_or_else(bad)?;
            if !placements.insert((*child, bits)) {
                continue;
            }
            if let Some(&owner) = owners.get(child) {
                copies.push((owner, geo, m));
            } else {
                owners.insert(*child, id);
                originals.push((id, geo, m));
            }
        }
    }
    let mut bindings = HashMap::new();
    for (owner, geo, m) in originals.into_iter().chain(copies) {
        let materials = match bindings.entry(owner) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let children = &links[&owner];
                let mut materials = vec![];
                for (&mat, material) in
                    children.iter().filter_map(|i| objects.get(i).filter(|o| o.name == "Material").map(|o| (i, *o)))
                {
                    let solid = Diffuse::resolve(material, &templates)?;
                    let texture = diffuse.get(&mat).copied();
                    if colors
                        && budget > 0
                        && let Some(tex) = texture
                        && let std::collections::hash_map::Entry::Vacant(e) = images.entry(tex)
                    {
                        let content = links
                            .get(&tex)
                            .into_iter()
                            .flatten()
                            .filter_map(|id| objects.get(id))
                            .find(|v| v.name == "Video")
                            .and_then(|v| v.child("Content").ok()?.fields.first());
                        let raw = if let Some(Field::Content(bytes)) = content {
                            budget = budget.checked_sub(bytes.len()).ok_or_else(bad)?;
                            Some(bytes.clone())
                        } else {
                            objects
                                .get(&tex)
                                .and_then(|o| o.child("RelativeFilename").ok()?.field(0).ok()?.text().ok())
                                .and_then(|file| super::resource_path::texture(path, file, &mut budget).ok())
                        };
                        // AssimpImport::collect_materials leaves unresolved images unbound.
                        e.insert(raw.and_then(|bytes| super::texture::Texture::scene(bytes, &mut budget).ok()));
                    }
                    materials.push((solid, texture));
                }
                e.insert(materials)
            }
        };
        if geo.field(2)?.text()? != "Mesh" {
            return Err(bad());
        }
        let Field::Positions(pts) = geo.child("Vertices")?.field(0)? else { return Err(bad()) };
        let Field::Indices(indices) = geo.child("PolygonVertexIndex")?.field(0)? else { return Err(bad()) };
        if !pts.len().is_multiple_of(3) || indices.last().is_some_and(|&v| v >= 0) {
            return Err(bad());
        }
        let apply = super::scene_transform(m);
        let [a, b, c, _] = m;
        let mirror = a[0] * (b[1] * c[2] - c[1] * b[2]) - a[1] * (b[0] * c[2] - b[2] * c[0])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
            < 0.;
        let polygon_count = indices.iter().filter(|&&v| v < 0).count();
        let layer = geo.child("LayerElementUV").ok();
        // Assimp splits each geometry by material in order of first
        // appearance. UVs remain indexed by the original polygon corner.
        let assignments =
            match geo.child("LayerElementMaterial").and_then(|n| n.child("Materials")).and_then(|m| m.field(0)) {
                Ok(Field::Indices(ids)) if ids.len() == 1 || ids.len() == polygon_count => ids.as_slice(),
                Ok(_) => return Err(bad()),
                Err(_) => &[-1][..],
            };
        let mut group_ids = HashMap::new();
        let mut groups: Vec<(i32, Vec<std::ops::Range<usize>>)> = vec![];
        let mut start = 0;
        for (face, end) in indices.iter().enumerate().filter_map(|(i, &v)| (v < 0).then_some(i + 1)).enumerate() {
            let mat = assignments[if assignments.len() == 1 { 0 } else { face }];
            let index = *group_ids.entry(mat).or_insert_with(|| {
                groups.push((mat, vec![]));
                groups.len() - 1
            });
            // AssimpImport removes point and line primitives after grouping.
            if end - start >= 3 {
                groups[index].1.push(start..end);
            } else if indices[start..end].iter().any(|&v| (if v < 0 { !v } else { v }) as usize >= pts.len() / 3) {
                return Err(bad());
            }
            start = end;
        }
        for (mat, polygons) in groups {
            // ConvertMaterialForMesh uses the default for missing or invalid assignments.
            let (solid, tex) =
                usize::try_from(mat).ok().and_then(|i| materials.get(i)).copied().unwrap_or(([204; 3], None));
            let texture = tex.and_then(|i| images.get(&i)).and_then(Option::as_ref);
            let mut uv = Vec::new();
            for polygon in polygons {
                let size = polygon.len();
                let base = vertices.len();
                uv.resize(size, [0.; 2]);
                for (corner, j) in polygon.enumerate() {
                    let index = indices[j];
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
                        uv[corner] = [pair[0], 1. - pair[1]];
                    }
                    let p = pts.get(k..).and_then(|s| s.get(..3)).ok_or_else(bad)?;
                    let v = apply([p[0], p[1], p[2]]);
                    if !v.iter().all(|x| x.is_finite()) {
                        return Err(bad());
                    }
                    vertices.push(v);
                }
                polygon::triangulate(&vertices[base..], mirror, &mut ear_budget, |triangle| {
                    if colors {
                        let uv = triangle.map(|i| uv[i]);
                        if let (Some(set), Some(image)) = (preview.as_deref_mut(), texture) {
                            set.record(image, samples.len(), uv);
                        }
                        samples.push(texture.map_or(solid, |t| t.sample(uv)));
                    }
                    faces.push(triangle.map(|i| base + i));
                })?;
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
    // FBXParser::ParseTokenAsFloat uses a 31-byte token buffer.
    if s.len() > 31 {
        return Ok(0.);
    }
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

#[test]
fn discarded_lines_count_against_the_instance_corner_limit() {
    let source = include_str!("../examples/fixtures/test.fbx");
    let lines = format!(
        r#"    Geometry: 3, "Geometry::Lines", "Mesh" {{
        Vertices: *6 {{
            a: 0,0,0,1,0,0
        }}
        PolygonVertexIndex: *6000 {{
            a: {}
        }}
    }}
"#,
        "0,-2,".repeat(3000).trim_end_matches(',')
    );
    let scene = source.replace("Objects: {", &format!("Objects: {{\n{lines}"));
    for copies in [1, 1000] {
        let links = "    C: \"OO\",3,2\n".repeat(copies);
        let data = scene.replace("Connections: {", &format!("Connections: {{\n{links}"));
        let result = import_scene(Path::new("lines.fbx"), false, ascii(&data).unwrap(), None);
        assert_eq!(result.is_ok(), copies == 1, "{copies} instances");
    }
}

#[test]
fn ascii_float_limit_counts_the_sign_and_decimal_point() {
    let value = format!("-1.{}", "0".repeat(28));
    assert_eq!(scalar(&value).unwrap(), -1.);
    assert_eq!(scalar(&(value + "0")).unwrap().to_bits(), 0);
}

#[test]
fn reject_invalid_scene_axis_and_unfinished_arrays() {
    let source = include_str!("../examples/fixtures/test.fbx");
    for axis in [-1, 3] {
        let global =
            format!("GlobalSettings: {{\nProperties70: {{\nP: \"UpAxis\", \"int\", \"Integer\", \"\",{axis}\n}}\n}}\n");
        let nodes = ascii(&(global + source)).unwrap();
        assert!(import_scene(Path::new("axis.fbx"), false, nodes, None).is_err());
    }
    assert!(ascii(&format!("{source}\na: 1,\n")).is_err());
}
