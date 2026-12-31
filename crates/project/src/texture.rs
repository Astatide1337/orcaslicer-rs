//! OBJ.cpp obj_to_textured_mesh and TexturePainting.cpp sample_original_face_colors.
use super::{LIMIT, MANY, bad};
use orca_mesh::obj::ObjInfo;
use std::{
    collections::BTreeMap,
    io::{Read, Result},
    path::Path,
};

#[derive(Clone)]
pub(super) struct Texture {
    width: usize,
    height: usize,
    channels: usize,
    orientation: u8,
    pixels: std::sync::Arc<Vec<u8>>,
}

impl Texture {
    fn read(path: &Path, budget: &mut usize) -> Result<Option<Self>> {
        let file = std::fs::File::open(path)?;
        if !file.metadata()?.is_file() {
            return Err(bad());
        }
        let mut reader = std::io::BufReader::new(file.take(LIMIT));
        if std::io::BufRead::fill_buf(&mut reader)?.starts_with(&[0xff, 0xd8]) {
            let mut bytes = Vec::new();
            reader.take(LIMIT + 1).read_to_end(&mut bytes)?;
            if bytes.len() as u64 > LIMIT {
                return Err(bad());
            }
            return Ok(Self::scene(bytes, budget).ok());
        }
        Ok(Self::decode(reader, budget).ok())
    }
    pub(super) fn scene(bytes: Vec<u8>, budget: &mut usize) -> Result<Self> {
        if bytes.starts_with(&[0xff, 0xd8]) {
            use zune_jpeg::{
                JpegDecoder,
                zune_core::{bytestream::ZCursor, colorspace::ColorSpace},
            };
            let mut jpeg = JpegDecoder::new(ZCursor::new(&bytes));
            jpeg.decode_headers().map_err(|_| bad())?;
            let info = jpeg.info().ok_or_else(bad)?;
            let (width, height) = (usize::from(info.width), usize::from(info.height));
            let cmyk = matches!(jpeg.input_colorspace(), Some(ColorSpace::CMYK | ColorSpace::YCCK));
            if cmyk {
                jpeg.set_options(jpeg.options().jpeg_set_out_colorspace(ColorSpace::CMYK));
            }
            let channels = if cmyk { 4 } else { 3 };
            let size = jpeg.output_buffer_size().ok_or_else(bad)?;
            if width == 0
                || height == 0
                || size != width.checked_mul(height).and_then(|n| n.checked_mul(channels)).ok_or_else(bad)?
            {
                return Err(bad());
            }
            *budget = budget.checked_sub(size).ok_or_else(bad)?;
            let orientation = if jpeg.exif().is_some() {
                libjpeg_turbo_rs::probe(&bytes).ok().and_then(|info| info.exif_orientation).unwrap_or(1)
            } else {
                1
            };
            let mut pixels = jpeg.decode().map_err(|_| bad())?;
            if pixels.len() != size {
                return Err(bad());
            }
            if cmyk {
                // OpenCV icvCvt_CMYK2BGR_8u_C4C3R rounds via a right shift.
                // Compact in place after charging for the full four-channel buffer.
                for i in 0..size / 4 {
                    let black = u16::from(pixels[i * 4 + 3]);
                    for c in 0..3 {
                        let ink = u16::from(pixels[i * 4 + c]);
                        pixels[i * 3 + c] = (black - (((255 - ink) * black) >> 8)) as u8;
                    }
                }
                pixels.truncate(size / 4 * 3);
            }
            return Ok(Self { width, height, channels: 3, orientation, pixels: pixels.into() });
        }
        Self::decode(std::io::Cursor::new(bytes), budget)
    }
    fn decode(reader: impl std::io::BufRead + std::io::Seek, budget: &mut usize) -> Result<Self> {
        let mut decoder = png::Decoder::new_with_limits(reader, png::Limits { bytes: *budget });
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
            orientation: 1,
            pixels: pixels.into(),
        })
    }

    fn size(&self) -> (usize, usize) {
        match self.orientation {
            5..=8 => (self.height, self.width),
            _ => (self.width, self.height),
        }
    }
    fn pixel(&self, x: usize, y: usize, k: usize) -> u8 {
        let (width, height) = self.size();
        let (x, y) = match self.orientation {
            2 => (width - 1 - x, y),
            3 => (width - 1 - x, height - 1 - y),
            4 => (x, height - 1 - y),
            5 => (y, x),
            6 => (y, width - 1 - x),
            7 => (height - 1 - y, width - 1 - x),
            8 => (height - 1 - y, x),
            _ => (x, y),
        };
        self.pixels[(y * self.width + x) * self.channels + if self.channels < 3 { 0 } else { k }]
    }
    pub(super) fn sample(&self, uv: [[f32; 2]; 3]) -> [u8; 3] {
        self.bilinear([0, 1].map(|i| (uv[0][i] + uv[1][i] + uv[2][i]) / 3.))
    }
    fn bilinear(&self, uv: [f32; 2]) -> [u8; 3] {
        let axis = |t: f32, size: usize| {
            let x = (t - t.floor()) * (size - 1) as f32;
            let i = (x as usize).min(size - 1);
            (i, (i + 1).min(size - 1), x - i as f32)
        };
        // OpenCV applies EXIF before sampling. Map the four bilinear
        // neighbors back to storage instead of copying the rotated image.
        let (width, height) = self.size();
        let (x0, x1, wx) = axis(uv[0], width);
        let (y0, y1, wy) = axis(uv[1], height);
        std::array::from_fn(|k| {
            let at = |x: usize, y: usize| f32::from(self.pixel(x, y, k));
            let row = |y| at(x0, y) * (1. - wx) + at(x1, y) * wx;
            (row(y0) * (1. - wy) + row(y1) * wy) as u8
        })
    }
}

mod oversample;

/// UVs retained for interactive conversion and original previews. Keep the
/// decoder's storage shared until the dialog closes.
pub struct TextureSet {
    limit: usize,
    remaining: usize,
    layers: Vec<TextureLayer>,
    indices: BTreeMap<usize, usize>,
}
pub struct TextureLayer {
    image: Texture,
    pub faces: Vec<(usize, [[f32; 2]; 3])>,
}
impl Default for TextureSet {
    fn default() -> Self {
        Self::with_limit(LIMIT as usize)
    }
}
impl TextureSet {
    pub fn with_limit(limit: usize) -> Self {
        Self { limit, remaining: limit, layers: vec![], indices: BTreeMap::new() }
    }
    pub fn remaining(&self) -> usize {
        self.remaining
    }
    pub(super) fn reset(&mut self) {
        *self = Self::with_limit(self.limit);
    }

    pub fn layers(&self) -> &[TextureLayer] {
        &self.layers
    }
    pub(super) fn record(&mut self, image: &Texture, face: usize, uv: [[f32; 2]; 3]) {
        // The layer owns a reference to each nonempty allocation, so its
        // address stays unique for the duration of this import.
        let key = image.pixels.as_ptr() as usize;
        let index = if let Some(&index) = self.indices.get(&key) {
            index
        } else {
            // Charge shared decoded pixels once, including spare capacity left
            // by in-place CMYK conversion. Bound small layers' overhead too.
            let charge = image.pixels.capacity() + std::mem::size_of::<TextureLayer>() + 128;
            if charge > self.remaining {
                return;
            }
            self.remaining -= charge;
            self.layers.push(TextureLayer { image: image.clone(), faces: Vec::new() });
            let index = self.layers.len() - 1;
            self.indices.insert(key, index);
            index
        };
        let faces = &mut self.layers[index].faces;
        if faces.len() == faces.capacity() {
            let entry = std::mem::size_of::<(usize, [[f32; 2]; 3])>();
            let additional = faces.capacity().max(4).min(self.remaining / entry);
            if additional == 0 {
                return;
            }
            faces.reserve_exact(additional);
            self.remaining -= additional * entry;
        }
        faces.push((face, uv));
    }
}
impl TextureLayer {
    pub fn size(&self) -> (usize, usize) {
        self.image.size()
    }
    pub fn rgba(&self) -> Vec<[u8; 4]> {
        let (w, h) = self.size();
        (0..h)
            .flat_map(|y| {
                (0..w).map(move |x| {
                    [self.image.pixel(x, y, 0), self.image.pixel(x, y, 1), self.image.pixel(x, y, 2), 255]
                })
            })
            .collect()
    }
}

/// Sample PNG and JPEG textures at triangle centroids. The CLI deliberately skips
/// texture painting when it constructs an assembly.
pub fn obj_texture_colors(info: &ObjInfo, dir: &Path, faces: usize) -> Result<Vec<[u8; 3]>> {
    obj_texture_samples(info, dir, faces, None)
}
pub fn obj_texture_samples(
    info: &ObjInfo,
    dir: &Path,
    faces: usize,
    mut preview: Option<&mut TextureSet>,
) -> Result<Vec<[u8; 3]>> {
    if let Some(set) = preview.as_deref_mut() {
        set.reset();
    }
    if faces == 0 || faces > MANY || info.pngs.is_empty() {
        return Err(bad());
    }
    let root = if dir.as_os_str().is_empty() { Path::new(".") } else { dir }.canonicalize()?;
    let mut textures = BTreeMap::new();
    let mut budget = LIMIT as usize;
    let mut first = None;
    for name in &info.material_order {
        let Some(m) = info.materials.get(name) else { continue };
        if m.map_kd.is_empty() || textures.contains_key(&m.map_kd) {
            continue;
        }
        let Some(path) = super::resource_path::obj_texture(&root, &m.map_kd) else { continue };
        // OBJ.cpp skips empty files, but a nonempty file gets a texture
        // index even when decoding later fails in TexturePainting.cpp.
        if path.metadata()?.len() == 0 {
            continue;
        }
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
            if let Some(Some(t)) = texture {
                let uv = info.uvs.get(i).copied().unwrap_or_default().map(|[u, v]| [u, 1. - v]);
                if let Some(set) = preview.as_deref_mut() {
                    set.record(t, i, uv);
                }
                t.sample(uv)
            } else {
                m.map_or([192; 3], |m| m.kd.map(|v| (v * 255.) as u8))
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_preview_preserves_uv_order_without_changing_samples() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/external.gltf");
        let mut textures = TextureSet::default();
        let (_, samples) = crate::load_textured_scene(&path, Some(&mut textures)).unwrap();
        assert_eq!(samples, crate::load_scene_samples(&path).unwrap().1);
        let [layer] = textures.layers() else { panic!("expected one shared image") };
        assert_eq!(layer.size(), (7, 5));
        assert_eq!(layer.rgba()[0], [253, 63, 235, 255]);
        assert_eq!(layer.faces.len(), 4);
        let data = include_bytes!("../examples/fixtures/mesh data.bin");
        let uv = |i: usize| {
            let f = |offset: usize| f32::from_le_bytes(data[offset..offset + 4].try_into().unwrap());
            [f(48 + 8 * i), 1. - f(52 + 8 * i)]
        };
        for (i, indices) in [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]].into_iter().enumerate() {
            assert_eq!(layer.faces[i], (i, indices.map(uv)));
        }
    }
}
