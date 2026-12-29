//! deps_src/admesh/stlinit.cpp and TriangleMesh.cpp STL import/export.
use super::{IndexedTriangleSet, MeshError, TriangleMesh, Vec3f, cross, normalized, sub};
use std::{
    io::{self, Write},
    path::Path,
};
mod repair;

#[derive(Debug)]
pub enum StlError {
    Io(io::Error),
    Truncated,
    WrongSize,
    Syntax(usize),
    Mesh(MeshError),
}
impl From<io::Error> for StlError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Clone, Copy, Debug)]
struct Facet {
    normal: Vec3f,
    v: [Vec3f; 3],
}
fn binary(data: &[u8]) -> Result<Vec<Facet>, StlError> {
    if !data.len().is_multiple_of(50) {
        return Err(StlError::WrongSize);
    }
    Ok(data
        .chunks_exact(50)
        .map(|f| {
            let mut words = f.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap()));
            let mut vector = || std::array::from_fn(|_| words.next().unwrap());
            Facet { normal: vector(), v: std::array::from_fn(|_| vector()) }
        })
        .collect())
}
fn ascii(data: &[u8]) -> Result<Vec<Facet>, StlError> {
    let lines = data
        .split_inclusive(|&x| x == b'\n')
        .flat_map(|line| line.chunks(99))
        .filter(|l| l.len() > 4 && !l.starts_with(b"solid") && !l.starts_with(b"endsolid"))
        .count();
    let n = (lines + 1) / 7;
    let mut rest = data;
    let mut facets = Vec::with_capacity(n);
    fn trim(s: &mut &[u8]) {
        *s = s.trim_ascii_start()
    }
    fn token<'a>(s: &mut &'a [u8]) -> &'a [u8] {
        trim(s);
        let i = s.iter().position(u8::is_ascii_whitespace).unwrap_or(s.len());
        let (t, tail) = s.split_at(i);
        *s = tail;
        t
    }
    fn line<'a>(s: &mut &'a [u8]) -> &'a [u8] {
        let i = s.iter().position(|&x| x == b'\n').map_or(s.len(), |i| i + 1);
        let (t, tail) = s.split_at(i);
        *s = tail;
        t
    }
    fn number(s: &mut &[u8]) -> Option<f32> {
        std::str::from_utf8(token(s)).ok()?.parse().ok()
    }
    for i in 0..n {
        for key in [b"endsolid".as_slice(), b"solid"] {
            trim(&mut rest);
            if rest.starts_with(key) {
                line(&mut rest);
            }
        }
        if token(&mut rest) != b"facet" || token(&mut rest) != b"normal" {
            return Err(StlError::Syntax(i));
        }
        let normal = match std::array::from_fn(|_| number(&mut rest)) {
            [Some(x), Some(y), Some(z)] => [x, y, z],
            _ => [0.; 3],
        };
        if token(&mut rest) != b"outer" || token(&mut rest) != b"loop" {
            return Err(StlError::Syntax(i));
        }
        let mut v = [[0.; 3]; 3];
        for p in &mut v {
            if token(&mut rest) != b"vertex" {
                return Err(StlError::Syntax(i));
            }
            for x in p {
                *x = number(&mut rest).ok_or(StlError::Syntax(i))?
            }
        }
        for end in [b"endloop".as_slice(), b"endfacet"] {
            trim(&mut rest);
            let l = line(&mut rest);
            if !l.starts_with(end) || !l.get(end.len()).is_some_and(u8::is_ascii_whitespace) {
                return Err(StlError::Syntax(i));
            }
        }
        facets.push(Facet { normal, v })
    }
    Ok(facets)
}
impl TriangleMesh {
    pub fn read_stl_file(path: impl AsRef<Path>, repair: bool) -> Result<Self, StlError> {
        Self::from_stl_bytes(&std::fs::read(path)?, repair, 80)
    }
    pub fn from_stl_bytes(bytes: &[u8], repair: bool, header_length: usize) -> Result<Self, StlError> {
        let header = header_length.max(80);
        let data = bytes.get(header..).ok_or(StlError::Truncated)?;
        let sample = data.get(4..132).ok_or(StlError::Truncated)?;
        let count = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
        let facets = if sample.iter().any(|&x| x > 127) || count * 50 + 4 == data.len() {
            if bytes.len() < 284 {
                return Err(StlError::Truncated);
            }
            binary(&data[4..])?
        } else {
            ascii(bytes)?
        };
        if let Some(i) = facets.iter().flat_map(|f| f.v).position(|v| v.iter().any(|x| !x.is_finite())) {
            return Err(StlError::Mesh(MeshError::NonFiniteVertex(i)));
        }
        Ok(Self::new(repair::indexed(facets, repair, true)))
    }
    pub fn write_ascii(&self, mut out: impl Write) -> io::Result<()> {
        fn vector(out: &mut impl Write, v: Vec3f) -> io::Result<()> {
            for x in v {
                let text = format!("{x:.8E}");
                let (m, e) = text.split_once('E').unwrap();
                write!(out, " {}{m}E{:+03}", if x.is_sign_negative() { "" } else { " " }, e.parse::<i32>().unwrap())?
            }
            writeln!(out)
        }
        writeln!(out, "solid  ")?;
        for i in 0..self.its.indices.len() {
            let [a, b, c] = self.its.triangle(i);
            write!(out, "  facet normal")?;
            vector(&mut out, normalized(cross(sub(b, a), sub(c, b))))?;
            writeln!(out, "    outer loop")?;
            for v in [a, b, c] {
                write!(out, "      vertex")?;
                vector(&mut out, v)?
            }
            writeln!(out, "    endloop\n  endfacet")?
        }
        writeln!(out, "endsolid  ")
    }
    pub fn write_binary(&self, mut out: impl Write) -> io::Result<()> {
        out.write_all(&[0; 80])?;
        let n = u32::try_from(self.its.indices.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
        out.write_all(&n.to_le_bytes())?;
        for i in 0..self.its.indices.len() {
            let [a, b, c] = self.its.triangle(i);
            let normal = normalized(cross(sub(b, a), sub(c, b)));
            for x in [normal, a, b, c].into_iter().flatten() {
                out.write_all(&x.to_le_bytes())?
            }
            out.write_all(&[0; 2])?
        }
        Ok(())
    }
}

impl IndexedTriangleSet {
    /// TriangleMesh::from_stl for generated facets (e.g. STEP), with normals
    /// computed from winding and the same repair pass as file-based input.
    pub fn repair_stl_facets(self) -> Self {
        let facets = (0..self.indices.len())
            .map(|i| {
                let v = self.triangle(i);
                Facet { normal: repair::normal(v), v }
            })
            .collect();
        repair::indexed(facets, true, false)
    }
}
