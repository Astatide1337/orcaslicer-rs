//! MarchingSquares.hpp, Format/SL1.cpp and SlicesToTriangleMesh.cpp.
use crate::{Display, archive::Archive};
use orca_geometry::{ExPolygon, Point, Polygon, Scale, diff_ex, triangulate_expolygons_3d, union_ex};
use orca_mesh::IndexedTriangleSet;
use std::io::{self, Cursor};

const LEFT: u8 = 1;
const DOWN: u8 = 2;
const RIGHT: u8 = 4;
const UP: u8 = 8;

struct Grid {
    pixels: Vec<u8>,
    width: i64,
    height: i64,
    dx: i64,
    dy: i64,
}

impl Grid {
    fn decode(bytes: &[u8], window: [u32; 2]) -> io::Result<Self> {
        let decoder = png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: 1 << 27 });
        let mut reader = decoder.read_info()?;
        let info = reader.info();
        if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Eight {
            return Err(io::Error::other("expected an 8-bit grayscale SLA layer"));
        }
        let width = i64::from(info.width);
        let height = i64::from(info.height);
        if width * height > 64 * 1024 * 1024 {
            return Err(io::Error::other("SLA layer too large"));
        }
        let mut pixels = vec![0; (width * height) as usize];
        reader.next_frame(&mut pixels)?;
        reader.finish()?;
        Ok(Self { pixels, width, height, dx: i64::from(window[0].max(1)), dy: i64::from(window[1].max(1)) })
    }
    fn value(&self, x: i64, y: i64) -> u8 {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            0
        } else {
            self.pixels[(y * self.width + x) as usize]
        }
    }
    // Search along the directed edge for the first pixel >= 128. The
    // corner tags, in contrast, use a strict greater-than comparison.
    fn crossing(&self, x: i64, y: i64, dir: u8) -> [i64; 2] {
        let (x, y, sx, sy, length) = match dir {
            LEFT => (x, y, 0, 1, self.dy),
            DOWN => (x, y + self.dy, 1, 0, self.dx),
            RIGHT => (x + self.dx, y + self.dy, 0, -1, self.dy),
            UP => (x + self.dx, y, -1, 0, self.dx),
            _ => unreachable!(),
        };
        let end_x = (x + sx * (length + 1)).clamp(0, self.width);
        let end_y = (y + sy * (length + 1)).clamp(0, self.height);
        let x = x.clamp(0, self.width - 1);
        let y = y.clamp(0, self.height - 1);
        let mut lo = 0;
        let mut hi = (end_x - x) * sx + (end_y - y) * sy;
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.value(x + mid * sx, y + mid * sy) < 128 {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        [x + lo * sx + i64::from(sx < 0), y + lo * sy + i64::from(sy < 0)]
    }
    fn rings(&self, pitch: [f64; 2], scale: Scale) -> io::Result<Vec<Polygon>> {
        let cols = (2 + self.width / self.dx) as usize;
        let rows = (2 + self.height / self.dy) as usize;
        let origin = |i: usize| (((i % cols) as i64 - 1) * self.dx, ((i / cols) as i64 - 1) * self.dy);
        let mut dirs = Vec::with_capacity(rows * cols);
        for i in 0..rows * cols {
            let (x, y) = origin(i);
            let flags = [(x, y), (x, y + self.dy), (x + self.dx, y + self.dy), (x + self.dx, y)];
            let mut mask = 0u8;
            for (bit, (cx, cy)) in flags.into_iter().enumerate() {
                mask |= u8::from(self.value(cx, cy) > 128) << bit;
            }
            dirs.push(!mask & ((mask >> 1) | ((mask & 1) << 3)));
        }
        let mut rings = Vec::new();
        for start in 0..dirs.len() {
            while dirs[start] != 0 {
                let mut points = Vec::new();
                let mut i = start;
                let mut prev = 0;
                loop {
                    let dir = match dirs.get(i).copied() {
                        Some(5) => {
                            if prev == UP {
                                LEFT
                            } else {
                                RIGHT
                            }
                        }
                        Some(10) => {
                            if prev == RIGHT {
                                UP
                            } else {
                                DOWN
                            }
                        }
                        Some(d @ (LEFT | RIGHT | UP | DOWN)) => d,
                        _ => return Err(io::Error::other("open SLA contour")),
                    };
                    let (x, y) = origin(i);
                    let [cx, cy] = self.crossing(x, y, dir);
                    points.push(Point::new(scale.scaled(cx as f64 * pitch[0]), scale.scaled(cy as f64 * pitch[1])));
                    dirs[i] &= !dir;
                    i = match dir {
                        LEFT => i - 1,
                        DOWN => i + cols,
                        RIGHT => i + 1,
                        UP => i - cols,
                        _ => unreachable!(),
                    };
                    if i == start {
                        break;
                    }
                    prev = dir;
                }
                if points.len() > 1 {
                    rings.push(Polygon { points });
                }
            }
        }
        Ok(rings)
    }
}

impl Archive {
    pub fn slices(&self, window: [u32; 2], scale: Scale) -> io::Result<Vec<Vec<ExPolygon>>> {
        let display = Display::from_profile(&self.profile)?;
        if display.pixels.iter().any(|&n| n < 2) || display.mm.iter().any(|d| !d.is_finite() || *d <= 0. || *d > 2147.)
        {
            return Err(io::Error::other("invalid SLA display dimensions"));
        }
        let pitch = std::array::from_fn(|i| display.mm[i] / (display.pixels[i] - 1) as f64);
        let mut size = display.mm.map(|v| scale.scaled(v));
        if display.portrait {
            size.swap(0, 1);
        }
        let mx = display.mirror[0] ^ display.portrait;
        let my = !display.mirror[1];
        self.images
            .iter()
            .map(|(_, bytes)| {
                let grid = Grid::decode(bytes, window)?;
                let mut polys = union_ex(&grid.rings(pitch, scale)?);
                for p in &mut polys {
                    for ring in std::iter::once(&mut p.contour).chain(&mut p.holes) {
                        for pt in &mut ring.points {
                            if mx {
                                pt.x = size[0] - pt.x;
                            }
                            if my {
                                pt.y = size[1] - pt.y;
                            }
                            if display.portrait {
                                std::mem::swap(&mut pt.x, &mut pt.y);
                            }
                        }
                        if mx ^ my ^ display.portrait {
                            ring.points.reverse();
                        }
                    }
                }
                Ok(polys)
            })
            .collect()
    }

    pub fn mesh(&self, window: [u32; 2], scale: Scale) -> io::Result<IndexedTriangleSet> {
        let get = |k| {
            self.profile
                .float(k)
                .filter(|z| z.is_finite() && *z > 0.)
                .ok_or_else(|| io::Error::other("invalid SLA layer height"))
        };
        let first = get("initial_layer_height")? as f32;
        let height = get("layer_height")?;
        let slices = self.slices(window, scale)?;
        let Some(bottom) = slices.first() else { return Ok(IndexedTriangleSet::default()) };
        let mut mesh = Builder::default();
        let mut z = first;
        for pair in slices.windows(2) {
            let next = (f64::from(z) + height) as f32;
            mesh.cap(&diff_ex(&pair[0], &pair[1]), z, false, scale);
            mesh.cap(&diff_ex(&pair[1], &pair[0]), z, true, scale);
            mesh.walls(&pair[1], z, next, scale);
            z = next;
        }
        mesh.cap(bottom, 0., true, scale);
        mesh.walls(bottom, 0., first, scale);
        mesh.cap(slices.last().unwrap(), z, false, scale);
        let mut mesh =
            IndexedTriangleSet::new(mesh.vertices, mesh.faces).map_err(|_| io::Error::other("invalid SLA mesh"))?;
        mesh.merge_vertices();
        mesh.remove_degenerate_faces();
        mesh.compactify_vertices();
        Ok(mesh)
    }
}

#[derive(Default)]
struct Builder {
    vertices: Vec<[f32; 3]>,
    faces: Vec<[usize; 3]>,
}
impl Builder {
    fn cap(&mut self, polys: &[ExPolygon], z: f32, down: bool, scale: Scale) {
        let start = self.vertices.len();
        self.vertices
            .extend(triangulate_expolygons_3d(polys, z.into(), down, scale).into_iter().map(|v| v.map(|x| x as f32)));
        self.faces.extend((start..self.vertices.len()).step_by(3).map(|i| [i, i + 1, i + 2]));
    }
    fn walls(&mut self, polys: &[ExPolygon], lo: f32, hi: f32, scale: Scale) {
        for poly in polys {
            for ring in std::iter::once(&poly.contour).chain(&poly.holes) {
                let base = self.vertices.len();
                let n = ring.points.len();
                for z in [lo, hi] {
                    self.vertices.extend(
                        ring.points.iter().map(|p| [scale.unscaled(p.x) as f32, scale.unscaled(p.y) as f32, z]),
                    );
                }
                for i in 0..n {
                    let a = base + i;
                    let b = base + (i + 1) % n;
                    self.faces.extend([[a, b, a + n], [b, b + n, a + n]]);
                }
            }
        }
    }
}
