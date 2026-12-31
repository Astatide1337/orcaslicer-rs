//! Format/objparser.cpp and Format/OBJ.cpp. Preserve declaration order separately from lookups.
use super::{IndexedTriangleSet, MeshError, TriangleMesh, Vec3f};
use std::{collections::BTreeMap, io, path::Path};
#[derive(Debug)]
pub enum ObjError {
    Io(io::Error),
    FaceSize(usize),
    Empty,
    Mesh(MeshError),
    LineTooLong,
    TooLarge,
}
impl From<io::Error> for ObjError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Default)]
pub struct Material {
    pub ka: Vec3f,
    pub kd: Vec3f,
    pub ks: Vec3f,
    pub ke: Vec3f,
    pub tf: Vec3f,
    pub ns: f32,
    pub ni: f32,
    pub d: f32,
    pub illum: f32,
    pub tr: f32,
    pub map_kd: String,
}
#[derive(Debug)]
pub struct MaterialSpan {
    pub name: String,
    pub face_start: usize,
    pub face_end: isize,
    pub vertex_first: usize,
    pub vertex_end: isize,
}
#[derive(Debug, Default)]
pub struct ObjInfo {
    pub vertex_colors: Vec<[f32; 4]>,
    pub face_colors: Vec<[f32; 4]>,
    pub uvs: Vec<[[f32; 2]; 3]>,
    pub is_single_mtl: bool,
    pub lost_material_name: String,
    pub usemtls: Vec<MaterialSpan>,
    pub materials: BTreeMap<String, Material>,
    pub material_order: Vec<String>,
    pub uv_map_pngs: BTreeMap<usize, String>,
    pub pngs: BTreeMap<String, bool>,
}
fn texture(s: &str) -> &str {
    fn pop<'a>(s: &mut &'a str) -> &'a str {
        let (a, b) = s.split_once(char::is_whitespace).unwrap_or((s, ""));
        *s = b.trim_start();
        a
    }
    let original = s.trim();
    let mut rest = original;
    while rest.starts_with('-') {
        let n = match pop(&mut rest) {
            "-s" | "-o" | "-t" => {
                let mut n = 0;
                while n < 3 && rest.split_ascii_whitespace().next().is_some_and(|s| s.parse::<f64>().is_ok()) {
                    pop(&mut rest);
                    n += 1
                }
                if n == 0 {
                    return original;
                }
                continue;
            }
            "-mm" => 2,
            "-bm" | "-boost" | "-texres" | "-clamp" | "-blendu" | "-blendv" | "-cc" | "-imfchan" | "-type" => 1,
            _ => return original,
        };
        for _ in 0..n {
            if pop(&mut rest).is_empty() {
                return original;
            }
        }
    }
    rest
}
// The file parser dispatches only complete lines and ignores unrecognized records.
fn records(text: &str) -> impl Iterator<Item = Result<(&str, &str), ObjError>> {
    text.split_inclusive(['\r', '\n']).filter(|line| line.ends_with(['\r', '\n'])).map(|line| {
        if line.len() > 65537 {
            return Err(ObjError::LineTooLong);
        }
        let (k, v) = line.trim_start().trim_end_matches(['\r', '\n']).split_once([' ', '\t']).unwrap_or(("", ""));
        Ok((k, v.trim_start()))
    })
}
fn number(s: &str) -> Option<f32> {
    Some(s.parse::<f64>().ok()? as f32)
}
impl ObjInfo {
    fn parse_mtl(&mut self, text: &str) -> Result<(), ObjError> {
        let mut current = None;
        for record in records(text) {
            let (key, value) = record?;
            if key == "newmtl" {
                self.material_order.push(value.to_owned());
                self.materials.insert(value.to_owned(), Material { tr: 1., ..Default::default() });
                current = self.materials.get_mut(value);
                continue;
            }
            let Some(m) = current.as_deref_mut() else {
                continue;
            };
            let mut nums = value.split_ascii_whitespace().map_while(number);
            let mut scalar = || nums.next().unwrap_or(0.);
            match key {
                "Ns" => m.ns = scalar(),
                "Ni" => m.ni = scalar(),
                "d" => m.d = scalar(),
                "illum" => m.illum = scalar(),
                "Tr" => m.tr = scalar(),
                "map_Kd" => m.map_kd = texture(value).to_owned(),
                _ => {
                    let v = std::array::from_fn(|_| scalar());
                    match key {
                        "Ka" => m.ka = v,
                        "Kd" => m.kd = v,
                        "Ks" => m.ks = v,
                        "Ke" => m.ke = v,
                        "Tf" => m.tf = v,
                        _ => (),
                    }
                }
            }
        }
        Ok(())
    }
    fn face(&mut self, i: usize, uv: [usize; 3], coords: &[[f32; 2]]) {
        let Some(span) =
            self.usemtls.iter().find(|s| self.usemtls.len() == 1 || (s.face_start <= i && i as isize <= s.face_end))
        else {
            return;
        };
        let Some(m) = self.materials.get(&span.name) else {
            if self.lost_material_name.is_empty() {
                self.lost_material_name.clone_from(&span.name)
            }
            return;
        };
        let merge = (0..3).all(|j| m.ka[j] + m.kd[j] <= 1.);
        let [r, g, b] = std::array::from_fn(|j| if merge { m.ka[j] + m.kd[j] } else { m.kd[j] }.clamp(0., 1.));
        self.face_colors.push([r, g, b, m.tr]);
        if !m.map_kd.is_empty() {
            self.pngs.insert(m.map_kd.clone(), false);
            self.uv_map_pngs.insert(i, m.map_kd.clone());
        }
        if !coords.is_empty() {
            self.uvs.push(uv.map(|k| coords.get(k).copied().unwrap_or_default()))
        }
    }
}
fn index(token: &str, n: usize) -> usize {
    let i = token.parse::<i32>().unwrap_or_default() as isize;
    if i < 0 { (n as isize + i) as usize } else { (i - 1) as usize }
}
pub fn load_obj(path: impl AsRef<Path>) -> Result<(TriangleMesh, ObjInfo), ObjError> {
    let path = path.as_ref();
    // Count every mtllib expansion, including repeated references. Special
    // files and streams have no trustworthy length.
    let mut remaining = u32::MAX as u64;
    let mut read = |path: &Path| -> io::Result<String> {
        use io::Read;
        let file = std::fs::File::open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() > remaining {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut text = String::new();
        file.take(remaining + 1).read_to_string(&mut text)?;
        remaining = remaining.checked_sub(text.len() as u64).ok_or(io::ErrorKind::InvalidData)?;
        Ok(text)
    };
    parse_obj(&read(path)?, |name| {
        let p = if Path::new(name).exists() {
            Path::new(name).to_owned()
        } else {
            path.parent().unwrap_or(Path::new("")).join(name)
        };
        if p.exists() { read(&p).map(Some) } else { Ok(None) }
    })
}
pub fn parse_obj(
    text: &str,
    mut library: impl FnMut(&str) -> io::Result<Option<String>>,
) -> Result<(TriangleMesh, ObjInfo), ObjError> {
    let mut info = ObjInfo::default();
    let mut vertices = Vec::new();
    let mut coords = Vec::new();
    let mut triangles = Vec::new();
    let mut cursor = 0;
    let mut color = false;
    let mut exists = false;
    for rec in records(text) {
        let (key, value) = rec?;
        if vertices.len() > 100_000_000
            || triangles.len() > 100_000_000
            || info.usemtls.len() > 100_000_000
            || coords.len() > 100_000_000
        {
            return Err(ObjError::TooLarge);
        }
        let tokens = value.split_ascii_whitespace();
        match key {
            "v" => {
                let Some(nums) = tokens.take(7).map(number).collect::<Option<Vec<_>>>() else {
                    continue;
                };
                if nums.len() < 3 {
                    continue;
                }
                vertices.push([nums[0], nums[1], nums[2]]);
                let mut c = [0.; 4];
                if nums.len() > 3 {
                    color = true;
                    c[3] = 1.;
                    for (x, v) in c.iter_mut().zip(&nums[3..]) {
                        *x = v.clamp(0., 1.)
                    }
                }
                info.vertex_colors.push(c)
            }
            "vt" => {
                let Some(nums) = tokens.map(number).collect::<Option<Vec<_>>>() else {
                    continue;
                };
                if (2..=3).contains(&nums.len()) {
                    coords.push([nums[0], nums[1]])
                }
            }
            "mtllib" if !value.is_empty() => {
                exists = true;
                if let Some(mtl) = library(value)? {
                    info.parse_mtl(&mtl)?
                }
            }
            "usemtl" => {
                let mut start = 0;
                if let Some(s) = info.usemtls.last_mut() {
                    s.vertex_end = cursor as isize;
                    start = (s.face_end + 1) as usize
                }
                info.usemtls.push(MaterialSpan {
                    name: value.to_owned(),
                    face_start: start,
                    face_end: start as isize - 1,
                    vertex_first: cursor,
                    vertex_end: -1,
                })
            }
            "f" => {
                let face: Vec<_> = tokens
                    .take_while(|s| !s.starts_with('#'))
                    .map(|s| {
                        let mut t = s.split('/');
                        (index(t.next().unwrap(), vertices.len()), index(t.next().unwrap_or(""), coords.len()))
                    })
                    .collect();
                if face.is_empty() {
                    continue;
                }
                if !(3..=4).contains(&face.len()) {
                    return Err(ObjError::FaceSize(face.len()));
                }
                cursor += face.len();
                if let Some(span) = info.usemtls.last_mut() {
                    span.vertex_end = cursor as isize;
                    span.face_end += face.len() as isize - 2
                }
                cursor += 1;
                for j in 2..face.len() {
                    triangles.push([face[0], face[j - 1], face[j]])
                }
            }
            _ => (),
        }
    }
    if triangles.is_empty() {
        return Err(ObjError::Empty);
    }
    if !color {
        info.vertex_colors.clear()
    }
    if !exists {
        info.usemtls.clear()
    }
    info.is_single_mtl = info.usemtls.len() == 1 && info.materials.len() == 1;
    let mut faces = Vec::with_capacity(triangles.len());
    let mut texture_bytes = 256usize << 20;
    for (i, t) in triangles.into_iter().enumerate() {
        faces.push(t.map(|v| v.0));
        if exists {
            info.face(i, t.map(|v| v.1), &coords);
            if let Some(name) = info.uv_map_pngs.get(&i) {
                texture_bytes = texture_bytes.checked_sub(name.len()).ok_or(ObjError::TooLarge)?
            }
        }
    }
    let mut its = IndexedTriangleSet::new(vertices, faces).map_err(ObjError::Mesh)?;
    if its.volume() < 0. {
        its.flip_triangles();
        for uv in &mut info.uvs {
            uv.swap(1, 2)
        }
    }
    Ok((TriangleMesh::new(its), info))
}
