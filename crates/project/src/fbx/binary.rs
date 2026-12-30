//! Kaydara binary FBX 7.x, including the wide offsets introduced in 7.5.
use super::*;
pub(super) const MAGIC: &[u8] = b"Kaydara FBX Binary  \0\x1a\0";
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    wide: bool,
    remaining: usize,
    nodes: usize,
}
impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self.at.checked_add(len).ok_or_else(bad)?;
        let b = self.data.get(self.at..end).ok_or_else(bad)?;
        self.at = end;
        Ok(b)
    }
    fn raw<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.bytes(N)?.try_into().map_err(|_| bad())
    }
    fn u32(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.raw()?) as usize)
    }
    fn size(&mut self) -> Result<usize> {
        if self.wide { usize::try_from(u64::from_le_bytes(self.raw()?)).map_err(|_| bad()) } else { self.u32() }
    }
    fn property(&mut self, keep: bool) -> Result<Field> {
        Ok(match self.raw::<1>()?[0] {
            b'L' => Field::Int(i64::from_le_bytes(self.raw()?)),
            b'I' => Field::Int(i32::from_le_bytes(self.raw()?) as i64),
            b'Y' => Field::Int(i16::from_le_bytes(self.raw()?) as i64),
            b'C' | b'B' => Field::Int(self.raw::<1>()?[0] as i64),
            b'D' => Field::Float(f64::from_le_bytes(self.raw()?) as f32),
            b'F' => Field::Float(f32::from_le_bytes(self.raw()?)),
            k @ (b'S' | b'R') => {
                let n = self.u32()?;
                let bytes = self.bytes(n)?;
                if k == b'R' && keep && n != 0 {
                    Field::Content(bytes.to_vec())
                } else if k == b'S' && keep {
                    Field::Text(String::from_utf8_lossy(bytes).into_owned())
                } else {
                    Field::None
                }
            }
            t @ (b'i' | b'd' | b'f' | b'l' | b'b' | b'c') => {
                let n = self.u32()?;
                let encoding = self.u32()?;
                let len = self.u32()?;
                let data = self.bytes(len)?;
                if !keep {
                    return Ok(Field::None);
                }
                let width = match t {
                    b'i' | b'f' => 4,
                    b'd' | b'l' => 8,
                    _ => 1,
                };
                let size = n.checked_mul(width).ok_or_else(bad)?;
                self.remaining = self.remaining.checked_sub(size).ok_or_else(bad)?;
                if n > 6_000_000 {
                    return Err(bad());
                }
                let raw = match encoding {
                    0 => data.to_vec(),
                    1 => miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, size).map_err(|_| bad())?,
                    _ => return Err(bad()),
                };
                if raw.len() != size {
                    return Err(bad());
                }
                match t {
                    b'i' => {
                        Field::Indices(raw.chunks_exact(4).map(|b| i32::from_le_bytes(b.try_into().unwrap())).collect())
                    }
                    b'd' => Field::Positions(
                        raw.chunks_exact(8).map(|b| f64::from_le_bytes(b.try_into().unwrap()) as f32).collect(),
                    ),
                    b'f' => Field::Positions(
                        raw.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect(),
                    ),
                    _ => Field::None,
                }
            }
            _ => return Err(bad()),
        })
    }
    fn nodes(&mut self, limit: usize, depth: usize) -> Result<Vec<Node>> {
        if depth > 64 {
            return Err(bad());
        }
        let mut out = vec![];
        while self.at < limit {
            let end = self.size()?;
            let count = self.size()?;
            let total = self.size()?;
            let length = self.raw::<1>()?[0] as usize;
            if end == 0 && count == 0 && total == 0 && length == 0 {
                break;
            }
            self.nodes = self.nodes.checked_sub(1).ok_or_else(bad)?;
            let name = std::str::from_utf8(self.bytes(length)?).map_err(|_| bad())?.to_owned();
            if end > limit || end < self.at || total > end - self.at || count > total {
                return Err(bad());
            }
            let stop = self.at + total;
            let keep = matches!(
                name.as_str(),
                "Geometry"
                    | "Model"
                    | "Vertices"
                    | "PolygonVertexIndex"
                    | "P"
                    | "C"
                    | "Material"
                    | "ObjectType"
                    | "PropertyTemplate"
                    | "ShadingModel"
                    | "Video"
                    | "Content"
                    | "Texture"
                    | "RelativeFilename"
                    | "UV"
                    | "UVIndex"
                    | "Materials"
            );
            let mut fields = vec![];
            for _ in 0..count {
                let f = self.property(keep)?;
                if keep {
                    if fields.len() >= 128 {
                        return Err(bad());
                    }
                    fields.push(f);
                }
            }
            if self.at != stop {
                return Err(bad());
            }
            let children = self.nodes(end, depth + 1)?;
            if self.at != end {
                return Err(bad());
            }
            out.push(Node { name, fields, children });
        }
        Ok(out)
    }
}
pub(super) fn parse(data: &[u8]) -> Result<Vec<Node>> {
    let mut r = Reader { data, at: MAGIC.len(), wide: false, remaining: 96 << 20, nodes: 300_000 };
    let version = r.u32()?;
    if !(7000..8000).contains(&version) {
        return Err(bad());
    }
    r.wide = version >= 7500;
    r.nodes(data.len(), 0)
}
