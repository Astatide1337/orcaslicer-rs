//! Pictures of plates: `decode_colored_png` of PNGReadWrite.cpp, `_add_thumbnail_file_to_archive` of bbs_3mf.cpp and
//! `tdefl_write_image_to_png_file_in_memory_ex` of miniz 3.
use miniz_oxide::deflate::core::{CompressorOxide, TDEFLFlush, compress_to_output};
use std::io::Cursor;

/// Pixels with red, green, blue and opacity. The first row is the lowest one, as OpenGL has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

/// Larger pictures are not worth reading for a thumbnail.
const MAX_BYTES: usize = 1 << 28;
const SMALL: usize = 128;

impl Picture {
    /// Reads a PNG with 8 bits each for three colours and opacity. The original keeps other kinds as they are.
    pub fn from_png(data: &[u8]) -> Option<Self> {
        let mut decoder = png::Decoder::new_with_limits(Cursor::new(data), png::Limits { bytes: MAX_BYTES });
        decoder.set_transformations(png::Transformations::IDENTITY);
        let mut reader = decoder.read_info().ok()?;
        let info = reader.info();
        if (info.color_type, info.bit_depth) != (png::ColorType::Rgba, png::BitDepth::Eight) {
            return None;
        }
        let (width, height) = (info.width as usize, info.height as usize);
        let size = reader.output_buffer_size().filter(|s| *s <= MAX_BYTES)?;
        let mut rows = vec![0; size];
        reader.next_frame(&mut rows).ok()?;
        reader.finish().ok()?;
        let pixels = rows.chunks_exact(width * 4).rev().flatten().copied().collect();
        Some(Self { width, height, pixels })
    }

    /// The same bytes as miniz writes.
    pub fn to_png(&self) -> Vec<u8> {
        self.png(1500)
    }
    pub(crate) fn png(&self, probes: u32) -> Vec<u8> {
        // Probes for the selected level and a zlib header.
        let mut compressor = CompressorOxide::new(probes | 0x1000);
        let mut data = vec![];
        let mut add = |bytes: &[u8], flush| {
            compress_to_output(&mut compressor, bytes, flush, |out| {
                data.extend_from_slice(out);
                true
            })
        };
        for row in self.pixels.chunks_exact(self.width * 4).rev() {
            add(&[0], TDEFLFlush::None);
            add(row, TDEFLFlush::None);
        }
        add(&[], TDEFLFlush::Finish);
        // miniz does not tell the level.
        data[..2].copy_from_slice(&[0x78, 0x01]);

        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let start = out.len();
            out.extend(kind);
            out.extend(data);
            let sum = crc32fast::hash(&out[start..]);
            out.extend(sum.to_be_bytes());
        };
        let size = [self.width, self.height].map(|v| (v as u32).to_be_bytes()).concat();
        chunk(b"IHDR", &[&size[..], &[8, 6, 0, 0, 0]].concat());
        chunk(b"IDAT", &data);
        chunk(b"IEND", &[]);
        out
    }

    /// The average of blocks of pixels. As in the original only a square picture keeps its shape.
    pub fn small(&self) -> Self {
        let mut pixels = vec![0; SMALL * SMALL * 4];
        let (width, height) = (self.width / SMALL, self.height / SMALL);
        for (row, column) in (0..SMALL).flat_map(|row| (0..SMALL).map(move |column| (row, column))) {
            // The original divides by the other side and writes outside of the picture if it is not square.
            let place = (row * height).checked_div(width).zip((column * width).checked_div(height));
            let Some(place) = place.map(|(row, column)| 4 * (row * SMALL + column)).filter(|p| *p < pixels.len())
            else {
                continue;
            };
            for channel in 0..4 {
                let sum: usize = (0..height)
                    .flat_map(|m| (0..width).map(move |n| (m, n)))
                    .map(|(m, n)| 4 * ((row * height + m) * self.width + column * width + n) + channel)
                    .map(|i| usize::from(self.pixels[i]))
                    .sum();
                pixels[place + channel] = (sum / width / height) as u8;
            }
        }
        Self { width: SMALL, height: SMALL, pixels }
    }
}
