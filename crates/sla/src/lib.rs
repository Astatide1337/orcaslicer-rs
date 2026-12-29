//! SLA/AGGRaster.hpp, RasterBase.cpp and Format/SL1.cpp (create_raster).
pub mod archive;
mod reconstruct;
mod statistics;
use orca_geometry::{ExPolygon, Point, Scale};
pub use statistics::{Exposure, Layer, Statistics};

/// Physical panel dimensions and pixel counts before orientation.
#[derive(Clone, Copy, Debug)]
pub struct Display {
    pub pixels: [usize; 2],
    pub mm: [f64; 2],
    pub portrait: bool,
    pub mirror: [bool; 2],
    pub gamma: f64,
}

pub struct Raster {
    size: [usize; 2],
    data: Vec<u8>,
    factor: [f64; 2],
    portrait: bool,
    mirror: [bool; 2],
    gamma: [u8; 256],
}

impl Display {
    pub fn raster(self, scale: Scale) -> Result<Raster, &'static str> {
        let mut size = self.pixels;
        let mut mm = self.mm;
        if self.portrait {
            size.swap(0, 1);
            mm.swap(0, 1);
        }
        if size.contains(&0)
            || size.iter().any(|&n| n > u16::MAX as usize)
            || size[0].saturating_mul(size[1]) > 64 * 1024 * 1024
            || mm.iter().any(|v| !v.is_finite() || *v <= 0.)
            || !self.gamma.is_finite()
        {
            return Err("invalid or oversized SLA display");
        }
        let gamma = std::array::from_fn(|i| {
            if self.gamma > 0. {
                ((i as f64 / 255.).powf(self.gamma) * 255.).round() as u8
            } else if i >= 128 {
                255
            } else {
                0
            }
        });
        Ok(Raster {
            size,
            data: vec![0; size[0] * size[1]],
            factor: std::array::from_fn(|i| scale.factor() / (mm[i] / size[i] as f64)),
            portrait: self.portrait,
            mirror: [self.portrait ^ self.mirror[0], !self.mirror[1]],
            gamma,
        })
    }
}

// Anti-Grain Geometry 2.4, agg_rasterizer_cells_aa.h and agg_rasterizer_scanline_aa.h.
// Split on row boundaries, then column boundaries. AGG carries the remainder
// between cells. Floor division from the original endpoint gives the same sum.
fn split(a: i64, b: i64, u: i64, v: i64, mut visit: impl FnMut(i64, i64, i64, i64, i64)) {
    let step = (b - a).signum();
    let (mut cell, end) = (a >> 8, b >> 8);
    let (mut start, mut value) = (a, u);
    while cell != end {
        let edge = (cell + i64::from(step > 0)) << 8;
        let next = u + ((edge - a).abs() * (v - u)).div_euclid((b - a).abs());
        visit(cell, start - cell * 256, edge - cell * 256, value, next);
        start = edge;
        value = next;
        cell += step;
    }
    visit(cell, start - cell * 256, b - cell * 256, value, v);
}

#[derive(Default)]
struct Cell {
    x: i64,
    cover: i64,
    area: i64,
}

impl Raster {
    pub fn resolution(&self) -> [usize; 2] {
        self.size
    }
    pub fn pixels(&self) -> &[u8] {
        &self.data
    }
    pub fn clear(&mut self) {
        self.data.fill(0);
    }

    fn transform(&self, p: Point) -> Result<[i64; 2], &'static str> {
        let mut xy = [p.x as f64 * self.factor[0], p.y as f64 * self.factor[1]];
        if self.portrait {
            xy.swap(0, 1);
        }
        for (i, v) in xy.iter_mut().enumerate() {
            if self.mirror[i] {
                *v = self.size[i] as f64 - *v;
            }
            if !v.is_finite() || v.abs() > 1_000_000. {
                return Err("SLA point outside supported raster range");
            }
        }
        Ok(xy.map(|v| (v * 256.).round() as i64))
    }

    pub fn draw(&mut self, polygon: &ExPolygon) -> Result<(), &'static str> {
        let [width, height] = self.size;
        let mut rows: Vec<Vec<Cell>> = (0..height).map(|_| Vec::new()).collect();
        for ring in std::iter::once(&polygon.contour).chain(&polygon.holes) {
            let mut prev = self.transform(*ring.points.last().ok_or("empty SLA contour")?)?;
            for &point in &ring.points {
                let [x, y] = self.transform(point)?;
                let [px, py] = prev;
                if (px - x).abs() >= 16384 * 256 {
                    return Err("SLA edge exceeds AGG subdivision limit");
                }
                split(py, y, px, x, |row, y0, y1, x0, x1| {
                    if y0 == y1 {
                        return;
                    }
                    if let Some(cells) = rows.get_mut(row as usize) {
                        split(x0, x1, y0, y1, |x, a, b, u, v| {
                            if u != v {
                                cells.push(Cell { x, cover: v - u, area: (a + b) * (v - u) });
                            }
                        });
                    }
                });
                prev = [x, y];
            }
        }
        for (cells, pixels) in rows.iter_mut().zip(self.data.chunks_exact_mut(width)) {
            cells.sort_unstable_by_key(|c| c.x);
            let mut iter = cells.iter().peekable();
            let mut cover = 0;
            while let Some(cell) = iter.next() {
                let mut area = cell.area;
                cover += cell.cover;
                while let Some(other) = iter.next_if(|c| c.x == cell.x) {
                    area += other.area;
                    cover += other.cover;
                }
                let blend = |pixel: &mut u8, value: i64| {
                    let alpha = self.gamma[(value >> 9).unsigned_abs().min(255) as usize];
                    let t = (255 - u16::from(*pixel)) * u16::from(alpha) + 128;
                    *pixel += (((t >> 8) + t) >> 8) as u8;
                };
                if let Some(pixel) = pixels.get_mut(cell.x as usize) {
                    blend(pixel, cover * 512 - area);
                }
                if let Some(next) = iter.peek() {
                    let first = (cell.x + 1).max(0) as usize;
                    let last = (next.x.max(0) as usize).min(width);
                    if cover != 0 && first < last {
                        for pixel in &mut pixels[first..last] {
                            blend(pixel, cover * 512);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl Raster {
    /// RasterBase.cpp uses miniz level six, grayscale, top row first.
    pub fn to_png(&self) -> Vec<u8> {
        use miniz_oxide::deflate::core::{CompressorOxide, TDEFLFlush, compress_to_output};
        let mut compressor = CompressorOxide::new(128 | 0x1000);
        let mut data = vec![];
        let mut add = |bytes: &[u8], flush| {
            compress_to_output(&mut compressor, bytes, flush, |out| {
                data.extend_from_slice(out);
                true
            })
        };
        for row in self.data.chunks_exact(self.size[0]) {
            add(&[0], TDEFLFlush::None);
            add(row, TDEFLFlush::None);
        }
        add(&[], TDEFLFlush::Finish);
        // miniz does not tell the level.
        data[..2].copy_from_slice(&[0x78, 0x01]);

        // miniz.c tdefl_flush_block can fall back to a stored block even
        // on tiny inputs. miniz_oxide disables that fallback up to 32 bytes.
        let raw_len = self.data.len() + self.size[1];
        if raw_len <= 32 && fixed_block_bits(&data[2..data.len() - 4]) / 8 + 1 >= raw_len {
            let n = raw_len as u16;
            let checksum = data.split_off(data.len() - 4);
            data.truncate(2);
            data.push(1);
            data.extend(n.to_le_bytes());
            data.extend((!n).to_le_bytes());
            for row in self.data.chunks_exact(self.size[0]) {
                data.push(0);
                data.extend(row);
            }
            data.extend(checksum);
        }

        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let start = out.len();
            out.extend(kind);
            out.extend(data);
            let sum = crc32fast::hash(&out[start..]);
            out.extend(sum.to_be_bytes());
        };
        let size = self.size.map(|v| (v as u32).to_be_bytes()).concat();
        chunk(b"IHDR", &[&size[..], &[8, 0, 0, 0, 0]].concat());
        chunk(b"IDAT", &data);
        chunk(b"IEND", &[]);
        out
    }
}

// tdefl counts only whole bytes before padding. A stream with <= 32 bytes
// of input has a single fixed Huffman block. Walk its codes up to EOB to
// distinguish a byte-aligned ending from up to seven bits of padding.
fn fixed_block_bits(block: &[u8]) -> usize {
    debug_assert_eq!(block[0] & 7, 3);
    let mut pos = 3;
    let read = |pos: &mut usize, n| {
        let mut code = 0usize;
        for _ in 0..n {
            code = code * 2 + usize::from((block[*pos / 8] >> (*pos % 8)) & 1);
            *pos += 1;
        }
        code
    };
    loop {
        let prefix = read(&mut pos, 7);
        match prefix {
            0 => return pos,
            1..=23 => {
                // Length <= 32, so only codes 257..=272 can occur.
                pos += (prefix - 1).saturating_sub(4) / 4;
                let distance = read(&mut pos, 5);
                pos += (distance / 2).saturating_sub(1);
            }
            24..=95 => pos += 1,
            100..=127 => pos += 2,
            _ => unreachable!("long match in tiny miniz block"),
        }
    }
}
