//! OBJ.cpp obj_to_textured_mesh and TexturePainting.cpp sample_original_face_colors.
use super::{LIMIT, bad};
use orca_mesh::obj::ObjInfo;
use std::{
    collections::BTreeMap,
    io::{Read, Result},
    path::Path,
};

struct Texture {
    width: usize,
    height: usize,
    channels: usize,
    pixels: Vec<u8>,
}

impl Texture {
    fn read(path: &Path, budget: &mut usize) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(bad());
        }
        let mut decoder =
            png::Decoder::new_with_limits(std::io::BufReader::new(file.take(LIMIT)), png::Limits { bytes: *budget });
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|_| bad())?;
        let len = reader.output_buffer_size().ok_or_else(bad)?;
        *budget = budget.checked_sub(len).ok_or_else(bad)?;
        let mut pixels = vec![0; len];
        let frame = reader.next_frame(&mut pixels).map_err(|_| bad())?;
        Ok(Self {
            width: frame.width as usize,
            height: frame.height as usize,
            channels: frame.color_type.samples(),
            pixels,
        })
    }

    fn sample(&self, uv: [[f32; 2]; 3]) -> [u8; 3] {
        let axis = |values: [f32; 3], size: usize| {
            let t = (values[0] + values[1] + values[2]) / 3.;
            let x = (t - t.floor()) * (size - 1) as f32;
            let i = (x as usize).min(size - 1);
            (i, (i + 1).min(size - 1), x - i as f32)
        };
        let (x0, x1, wx) = axis(uv.map(|v| v[0]), self.width);
        let (y0, y1, wy) = axis(uv.map(|v| 1. - v[1]), self.height);
        std::array::from_fn(|k| {
            let at = |x: usize, y: usize| {
                f32::from(self.pixels[(y * self.width + x) * self.channels + if self.channels < 3 { 0 } else { k }])
            };
            let row = |y| at(x0, y) * (1. - wx) + at(x1, y) * wx;
            (row(y0) * (1. - wy) + row(y1) * wy) as u8
        })
    }
}

/// Sample PNG textures at triangle centroids. The CLI deliberately skips
/// texture painting when it constructs an assembly.
pub fn obj_texture_colors(info: &ObjInfo, dir: &Path, faces: usize) -> Result<Vec<[u8; 3]>> {
    if faces == 0 || faces > 8_000_000 || info.pngs.is_empty() {
        return Err(bad());
    }
    let mut textures = BTreeMap::new();
    let mut budget = LIMIT as usize;
    let mut first = None;
    for name in &info.material_order {
        let Some(m) = info.materials.get(name) else { continue };
        if m.map_kd.is_empty() || textures.contains_key(&m.map_kd) {
            continue;
        }
        let path = dir.join(&m.map_kd);
        let path = if path.exists() {
            path
        } else {
            let Some(parent) = path.parent() else { continue };
            let Some(name) = path.file_name() else { continue };
            let Some(found) = std::fs::read_dir(parent)
                .into_iter()
                .flatten()
                .flatten()
                .find(|e| e.file_name().eq_ignore_ascii_case(name))
            else {
                continue;
            };
            found.path()
        };
        let texture = Texture::read(&path, &mut budget)?;
        first.get_or_insert(&m.map_kd);
        textures.insert(&m.map_kd, texture);
    }
    let fallback = textures.get(first.ok_or_else(bad)?);
    Ok((0..faces)
        .map(|i| {
            let m = info
                .usemtls
                .iter()
                .find(|s| s.face_start <= i && i as isize <= s.face_end)
                .and_then(|s| info.materials.get(&s.name));
            let texture = m.map_or(fallback, |m| textures.get(&m.map_kd));
            if let Some(t) = texture {
                t.sample(info.uvs.get(i).copied().unwrap_or_default())
            } else {
                m.map_or([192; 3], |m| m.kd.map(|v| (v * 255.) as u8))
            }
        })
        .collect())
}
