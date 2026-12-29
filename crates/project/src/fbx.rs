//! AssimpImport.cpp geometry for ASCII FBX 7, single triangle mesh with a local translation and scale.
//! Reject binary files, hierarchies, rotation and deformation.
use super::*;

fn unique<'a>(text: &'a str, key: &str) -> Result<&'a str> {
    let mut matches = text.lines().map(str::trim).filter_map(|l| l.strip_prefix(key));
    let line = matches.next().ok_or_else(bad)?;
    if matches.next().is_some() {
        return Err(bad());
    }
    Ok(line.trim())
}
fn array<'a>(text: &'a str, key: &str) -> Result<impl Iterator<Item = &'a str>> {
    let header = unique(text, key)?;
    let count = header
        .strip_prefix('*')
        .and_then(|s| s.strip_suffix('{'))
        .and_then(|s| s.trim().parse::<usize>().ok())
        .ok_or_else(bad)?;
    let data = text
        .split_once(key)
        .and_then(|(_, s)| s.split_once('{'))
        .and_then(|(_, s)| s.split_once('}'))
        .and_then(|(s, _)| s.trim().strip_prefix("a:"))
        .ok_or_else(bad)?;
    let values = data.split(',').map(str::trim);
    if count > 6_000_000 || count == 0 || !count.is_multiple_of(3) || values.clone().count() != count {
        return Err(bad());
    }
    Ok(values)
}
fn property(line: &str) -> Result<[f32; 3]> {
    let mut parts = line.rsplit(',').map(|v| scalar(v.trim()));
    let mut next = || parts.next().ok_or_else(bad)?;
    let z = next()?;
    let y = next()?;
    let x = next()?;
    Ok([x, y, z])
}
pub fn load_fbx(path: &Path) -> Result<Model> {
    let mut text = String::new();
    std::fs::File::open(path)?.take((32 << 20) + 1).read_to_string(&mut text)?;
    if text.len() > 32 << 20 || !unique(&text, "FBXVersion:")?.starts_with('7') || text.contains("Deformer:") {
        return Err(bad());
    }
    let id = |key| -> Result<i64> {
        let (id, kind) = unique(&text, key)?.split_once(',').ok_or_else(bad)?;
        if !kind.trim_end_matches('{').trim().ends_with("\"Mesh\"") {
            return Err(bad());
        }
        id.trim().parse().map_err(|_| bad())
    };
    let geometry = id("Geometry:")?;
    let node = id("Model:")?;
    let mut links = vec![];
    let mut translation = [0.; 3];
    let mut scale = [1.; 3];
    for line in text.lines().map(str::trim) {
        if let Some(link) = line.strip_prefix("C:") {
            let mut fields = link.split(',').map(str::trim);
            if fields.next() != Some("\"OO\"") || links.len() >= 2 {
                return Err(bad());
            }
            let mut next = || fields.next().and_then(|s| s.parse::<i64>().ok()).ok_or_else(bad);
            links.push((next()?, next()?));
        }
        if let Some(p) = line.strip_prefix("P:") {
            match p.trim().split(',').next() {
                Some("\"Lcl Translation\"") => translation = property(p)?,
                Some("\"Lcl Scaling\"") => scale = property(p)?,
                Some("\"Lcl Rotation\"") if property(p)? == [0.; 3] => {}
                _ => return Err(bad()),
            }
        }
    }
    if geometry == node || node == 0 || !links.contains(&(geometry, node)) || !links.contains(&(node, 0)) {
        return Err(bad());
    }
    let mut positions = array(&text, "Vertices:")?.map(scalar);
    let mut points = vec![];
    while let Some(x) = positions.next() {
        let p = [x?, positions.next().ok_or_else(bad)??, positions.next().ok_or_else(bad)??];
        points.push(std::array::from_fn::<_, 3, _>(|i| p[i] * scale[i] + translation[i]));
    }
    let mut vertices = vec![];
    let mut faces = vec![];
    for (k, value) in array(&text, "PolygonVertexIndex:")?.enumerate() {
        let index = value.parse::<i32>().map_err(|_| bad())?;
        if (k % 3 == 2) != (index < 0) {
            return Err(bad());
        }
        let i = if index < 0 { !index } else { index };
        vertices.push(*points.get(i as usize).ok_or_else(bad)?);
        if k % 3 == 2 {
            faces.push(if scale[0] * scale[1] * scale[2] < 0. { [k, k - 1, k - 2] } else { [k - 2, k - 1, k] })
        }
    }
    super::gltf::import(path, vertices, faces)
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
