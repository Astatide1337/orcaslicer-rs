//! GCode/Thumbnails.cpp and Thumbnails.hpp. Input rows run bottom to top.
mod render;
use crate::Picture;
use base64::{Engine, engine::general_purpose::STANDARD};
use orca_config::enums::GCodeThumbnailsFormat as Format;
pub use render::{PICTURES, SaveMode, Scene, View};
use std::fmt::Write;

fn rgb565(r: u8, g: u8, b: u8) -> u16 {
    (u16::from(r >> 3) << 11) | (u16::from(g >> 2) << 5) | u16::from(b >> 3)
}

fn colpic(image: &Picture) -> String {
    let (mut w, mut h) = (image.width, image.height);
    if w.max(h) > 512 {
        let aspect = w as f64 / h as f64;
        if aspect > 1. {
            w = 512;
            h = (512. / aspect) as usize;
        } else {
            h = 512;
            w = (512. * aspect) as usize;
        }
    }
    // The reference uses the first w*h pixels after capping dimensions, without resampling.
    let mut index = vec![usize::MAX; 65536];
    let mut palette: Vec<(u32, u16)> = vec![];
    let mut pixels = Vec::with_capacity(w * h);
    for row in image.pixels[..w * h * 4].chunks_exact((4 * w).max(1)).rev() {
        for p in row.chunks_exact(4) {
            let color = if p[3] == 0 { rgb565(46, 51, 72) } else { rgb565(p[0], p[1], p[2]) };
            pixels.push(color);
            if palette.len() < 1024 {
                let i = &mut index[color as usize];
                if *i == usize::MAX {
                    *i = palette.len();
                    palette.push((0, color));
                }
                palette[*i].0 += 1;
            }
        }
    }
    // Insertion before equal counts reverses ties.
    palette.reverse();
    palette.sort_by_key(|p| std::cmp::Reverse(p.0));
    let mut data = vec![0u8; 32];
    data[0] = 3;
    for (i, (_, color)) in palette.iter().enumerate() {
        index[*color as usize] = i;
        data.extend(color.to_le_bytes());
    }
    let start = data.len();
    let mut bank = 0;
    for run in pixels.chunk_by(|a, b| a == b) {
        let i = index[run[0] as usize];
        let i = if i == usize::MAX { 0 } else { i as u16 };
        let next = (i >> 5) as u8;
        let low = i as u8 & 31;
        if bank != next {
            data.push(224 + next);
            bank = next;
        }
        for group in run.chunks(255) {
            let n = group.len() as u8;
            if n <= 6 {
                data.push((n << 5) + low);
            } else {
                data.extend([low, n]);
            }
        }
    }
    for (i, n) in [w, h, 0x05ddc33c, palette.len() * 2, data.len() - start].into_iter().enumerate() {
        data[4 + i * 4..8 + i * 4].copy_from_slice(&(n as u32).to_le_bytes());
    }
    data.resize(data.len() + 3 - data.len() % 3, 0);
    data.chunks_exact(3)
        .flat_map(|p| [p[0] >> 2, ((p[0] & 3) << 4) | (p[1] >> 4), ((p[1] & 15) << 2) | (p[2] >> 6), p[2] & 63])
        .map(|v| if v == 44 { '~' } else { char::from(v + 48) })
        .collect()
}

pub fn blocks(spec: &str, mut render: impl FnMut(usize, usize) -> Picture) -> Result<String, String> {
    use libjpeg_turbo_rs::{PixelFormat, Subsampling, compress};
    let mut out = String::new();
    let mut first = true;
    if spec.is_empty() {
        return Ok(out);
    }
    let (definitions, errors) = orca_config::thumbnails::parse_list(spec, "PNG");
    if errors.any() {
        return Err(format!("Invalid thumbnails value:{}", errors.message()));
    }
    let mut items = definitions.into_iter().peekable();
    while let Some((format, size)) = items.next() {
        let [w, h] = size.map(|x| x as usize);
        if w == 0 || h == 0 {
            continue;
        }
        let image = render(w, h);
        if (image.width, image.height, image.pixels.len()) != (w, h, w * h * 4) {
            return Err("Invalid thumbnail dimensions".into());
        }
        let flipped = || image.pixels.chunks_exact(4 * w).rev().flatten().copied().collect::<Vec<_>>();
        match format {
            Format::Btttft => {
                write!(out, ";{w:04x}{h:04x}\r\n").unwrap();
                for row in image.pixels.chunks_exact(w * 4).rev() {
                    out.push(';');
                    for p in row.chunks_exact(4) {
                        let c = |v: u8| (u16::from(v) * u16::from(p[3]) / 255) as u8;
                        let mut rgb = rgb565(c(p[0]), c(p[1]), c(p[2]));
                        if matches!(rgb, 0x20 | 0x841 | 0x861) {
                            rgb = 0;
                        }
                        write!(out, "{rgb:04x}").unwrap();
                    }
                    out.push_str("\r\n");
                }
                if items.peek().is_none() {
                    out.push_str("; bigtree thumbnail end\r\n\r\n");
                }
            }
            Format::ColPic => {
                write!(out, "\n\n;{}image:{}\n\n", if first { 'g' } else { 's' }, colpic(&image)).unwrap();
                first = false;
            }
            _ => {
                let (tag, data) = match format {
                    Format::Jpg => (
                        "thumbnail_JPG",
                        compress(&flipped(), w, h, PixelFormat::Rgba, 85, Subsampling::S420)
                            .map_err(|e| e.to_string())?,
                    ),
                    Format::Qoi => {
                        ("thumbnail_QOI", qoi::encode_to_vec(flipped(), w as u32, h as u32).map_err(|e| e.to_string())?)
                    }
                    _ => ("thumbnail", image.png(128)),
                };
                let encoded = STANDARD.encode(data);
                writeln!(out, "; THUMBNAIL_BLOCK_START\n\n;\n; {tag} begin {w}x{h} {}", encoded.len()).unwrap();
                for chunk in encoded.as_bytes().chunks(78) {
                    writeln!(out, "; {}", std::str::from_utf8(chunk).unwrap()).unwrap();
                }
                writeln!(out, "; {tag} end\n; THUMBNAIL_BLOCK_END\n").unwrap();
            }
        }
    }
    Ok(out)
}

#[test]
fn complete_blocks_match_cpp() {
    // stdout of oracle/thumbnails/main.cpp 48 48 SPEC, with the bytes below on stdin.
    let spec = "48x48/PNG,48x48/JPG,48x48/QOI,48x48/COLPIC,48x48/COLPIC,48x48/BTT_TFT";
    let text = blocks(spec, |width, height| Picture {
        width,
        height,
        pixels: (0..width * height * 4).map(|i| (i * 17 + i / 53) as u8).collect(),
    })
    .unwrap();
    assert_eq!(format!("{:x}", md5::compute(text)), "405a55c00e827d5797ec821af7449bb7");
    assert!(blocks("1000x30/PNG", |_, _| unreachable!()).is_err());
}
