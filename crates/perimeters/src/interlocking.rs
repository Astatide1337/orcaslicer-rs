//! InterlockingGenerator and the prism dilation used by VoxelUtils.
use orca_config::{enums::InfillPattern, static_config::PrintObjectConfig};
use orca_fill::{Fill, FillParams, SurfaceFillOrder, SweepLayer};
use orca_geometry::*;
use std::collections::HashSet;

type Cell = [Coord; 3];
type Regions = Vec<ExPolygon>;
#[derive(Clone, Copy)]
pub struct InterlockingRegion {
    pub external_extruder: i32,
    /// External perimeter flow at 0.1 mm layer height, in scaled coordinates.
    pub line_width: Coord,
}
struct Grid {
    size: Cell,
    scale: Scale,
}
fn prism(k: Coord) -> Vec<Cell> {
    let range = -k / 2..k - k / 2;
    let mult = k * k * k;
    let distance = |n| if n == 0 { 0 } else { mult * n / if n < 0 { range.start } else { range.end - 1 } };
    let mut cells = vec![];
    for x in range.clone() {
        for y in range.clone() {
            if distance(x) + distance(y) <= mult {
                cells.extend(range.clone().map(|z| [x, y, z]));
            }
        }
    }
    cells
}
impl Grid {
    fn cell(&self, p: Cell) -> Cell {
        // The extra decrement applies even at exact negative multiples.
        std::array::from_fn(|i| p[i] / self.size[i] - Coord::from(p[i] < 0))
    }
    fn walk(&self, a: Cell, b: Cell, emit: &mut impl FnMut(Cell)) {
        let mut current = self.cell(a);
        emit(current);
        if current == self.cell(b) {
            return;
        }
        loop {
            let mut first = f64::MAX;
            let mut axis = 0;
            for i in 0..2 {
                let delta = b[i] - a[i];
                if delta == 0 {
                    continue;
                }
                let boundary = (current[i] + Coord::from(delta > 0)) * self.size[i];
                let t = (boundary - a[i]) as f64 / delta as f64;
                if t < first {
                    first = t;
                    axis = i;
                }
            }
            if first > 1. {
                break;
            }
            current[axis] += (b[axis] - a[axis]).signum();
            emit(current)
        }
    }
    fn dots(&self, poly: &ExPolygon, z: Coord, emit: &mut impl FnMut(Cell)) {
        let step = self.size[0];
        let mut fill = Fill { spacing: self.scale.unscaled(step), overlap: 0., loop_clipping: 0, scale: self.scale };
        let params = FillParams {
            density: 1.,
            anchor_length: 1000.,
            anchor_length_max: 0.,
            dont_sort: false,
            multiline: 1,
            order: SurfaceFillOrder::Default,
            dont_adjust: true,
            smooth_factor: 0.,
            resolution: 0.0125,
        };
        let sweep = SweepLayer {
            pattern: InfillPattern::AlignedRectilinear,
            angle: std::f32::consts::FRAC_PI_2,
            layer: 0,
            z: 0.,
            bounds: poly.extents(),
            lattice_angles: [0.; 2],
            overhang_angle: 0.,
            link_max_length: 0,
            horizontal_move: 0.,
            symmetry_axis: None,
        };
        for line in fill.rectilinear(poly, params, sweep) {
            let (mut a, mut b) = (line.points[0], line.points[1]);
            if a.y > b.y {
                std::mem::swap(&mut a, &mut b)
            }
            let mut y = a.y - a.y % step - step;
            while y < b.y {
                if y >= a.y {
                    emit(self.cell([a.x + step / 2, y + step / 2, z]))
                }
                y += step;
            }
        }
    }
    fn shell(&self, layers: &[Regions], k: Coord) -> (HashSet<Cell>, Vec<Cell>) {
        let kernel = prism(k);
        let mut seen = HashSet::new();
        let mut order = vec![];
        let mut add = |[x, y, z]: Cell| {
            for &[dx, dy, dz] in &kernel {
                let p = [x + dx, y + dy, z + dz];
                if p[2] >= 0 && seen.insert(p) {
                    order.push(p)
                }
            }
        };
        let half = self.size.map(|x| x / 2);
        let [dx, dy, dz] = half.map(|x| x * (1 - k % 2));
        for (i, layer) in layers.iter().enumerate() {
            let z = i as Coord + dz;
            for ring in layer.iter().flat_map(ExPolygon::contours) {
                let Some(&last) = ring.points.last() else { continue };
                let point = |p: Point| [p.x + dx, p.y + dy, z];
                let mut a = point(last);
                for &p in &ring.points {
                    let b = point(p);
                    self.walk(a, b, &mut add);
                    a = b;
                }
            }
            let skin = if i == 0 { layer.clone() } else { xor_ex(layer, &layers[i - 1]) };
            for mut poly in opening_ex(&skin, self.size[0] as f32 / 2., Join::MITER) {
                poly.translate(Point::new(dx - half[0], dy - half[1]));
                self.dots(&poly, z - half[2], &mut add);
            }
        }
        (seen, order)
    }
}
fn rotate(polys: &mut [ExPolygon], angle: f64) {
    for p in polys {
        p.rotate(angle, Point::new(0, 0))
    }
}
fn rect(x: Coord, y: Coord, w: Coord, h: Coord) -> Polygon {
    Polygon::new(vec![Point::new(x, y), Point::new(x + w, y), Point::new(x + w, y + h), Point::new(x, y + h)])
}
// The two-ExPolygons overload concatenates both inputs as subjects.
fn combine(a: &[ExPolygon], b: &[ExPolygon]) -> Regions {
    let mut both = a.to_vec();
    both.extend_from_slice(b);
    union_ex(&both)
}
fn thin_areas(pair: [&Regions; 2], near: &[Polygon], line: Coord, detect: Coord, expand: Coord) -> [Regions; 2] {
    let grow = |p: &Regions| offset_ex(p, line as f32, Join::MITER);
    let [a, b] = pair;
    let shrunk = offset_ex(&combine(&grow(a), &grow(b)), (-2 * line) as f32, Join::MITER);
    let mut border = pair.map(|p| diff_ex(p, &shrunk));
    for _ in 0..detect / line + 2 {
        let [x, y] = border.each_ref().map(grow);
        border = [diff_ex(&x, &y), diff_ex(&y, &x)];
    }
    let large = pair.map(|p| opening_ex(p, detect as f32, Join::MITER));
    let expanded = [0, 1].map(|i| {
        let thin = offset_ex(&diff_ex(pair[i], &large[i]), expand as f32, Join::MITER);
        let overlap = intersection_ex(&large[1 - i], &thin);
        offset_ex(&intersection_ex(&intersection_ex(&overlap, near), &border[i]), 5., Join::MITER)
    });
    let close = (line / 4) as f32;
    [0, 1].map(|i| closing_ex(&diff_ex(&combine(pair[i], &expanded[i]), &expanded[1 - i]), close, close, Join::MITER))
}
/// Layers are indexed by printing region. Affected slices become internal surfaces.
pub fn interlock(layers: &mut [Vec<Regions>], regions: &[InterlockingRegion], cfg: &PrintObjectConfig, scale: Scale) {
    if !cfg.interlocking_beam
        || cfg.interlocking_beam_layer_count < 1
        || cfg.interlocking_depth < 1
        || cfg.interlocking_beam_width < EPSILON
    {
        return;
    }
    let angle = cfg.interlocking_orientation.to_radians() as f32 as f64;
    let w = scale.scaled(cfg.interlocking_beam_width);
    let h = cfg.interlocking_beam_layer_count as Coord;
    let grid = Grid { size: [2 * w, 2 * w, 2 * h], scale };
    let avoid = cfg.interlocking_boundary_avoidance as Coord;
    for a in 0..regions.len() {
        for b in a + 1..regions.len() {
            if regions[a].external_extruder == regions[b].external_extruder {
                continue;
            }
            let shell = |r: usize| {
                let rotated: Vec<_> = layers
                    .iter()
                    .map(|l| {
                        let mut polys = l[r].clone();
                        rotate(&mut polys, angle);
                        polys
                    })
                    .collect();
                grid.shell(&rotated, cfg.interlocking_depth as Coord)
            };
            let first = shell(a).0;
            let second = shell(b).1;
            let mut cells = crate::arachne::hash_order(second, |p| {
                p.into_iter().fold(89i32, |acc, x| acc.wrapping_mul(31).wrapping_add(x as i32)) as usize
            });
            cells.retain(|p| first.contains(p));
            if cells.is_empty() {
                continue;
            }
            let mut outlines: Vec<_> = layers
                .iter()
                .map(|l| {
                    let mut both = l[a].clone();
                    both.extend_from_slice(&l[b]);
                    let mut polys = closing_ex(&both, 100., 100., Join::MITER);
                    rotate(&mut polys, angle);
                    polys
                })
                .collect();
            // An empty layer exposes the top skin to the air filter.
            outlines.push(vec![]);
            if avoid > 0 {
                let air = grid.shell(&outlines, avoid).0;
                cells.retain(|p| !air.contains(p));
                let line = regions[a].line_width.min(regions[b].line_width);
                let detect = w * avoid + 5;
                let mut near = vec![vec![]; layers.len()];
                for &[x, y, z] in &cells {
                    for pl in near.iter_mut().skip((z * 2 * h) as usize).take((2 * h) as usize) {
                        pl.push(rect(x * 2 * w, y * 2 * w, 2 * w, 2 * w))
                    }
                }
                for (l, p) in layers.iter_mut().zip(near) {
                    let mut area = offset(&union(&closing(&p, 5., 5., Join::MITER)), detect as f32, Join::MITER);
                    for ring in &mut area {
                        ring.rotate(angle, Point::new(0, 0))
                    }
                    [l[a], l[b]] = thin_areas([&l[a], &l[b]], &area, line, detect, detect - w);
                }
            }
            let mut blocks = vec![[vec![], vec![]]; layers.len().div_ceil(h as usize)];
            for [x, y, z] in cells {
                for (axis, block) in blocks.iter_mut().skip((2 * z) as usize).take(2).enumerate() {
                    for (i, part) in block.iter_mut().enumerate() {
                        let mut p = rect(i as Coord * w, 0, w, 2 * w);
                        if axis == 1 {
                            for q in &mut p.points {
                                std::mem::swap(&mut q.x, &mut q.y)
                            }
                        }
                        p.translate(Point::new(x * 2 * w, y * 2 * w));
                        part.push(p);
                    }
                }
            }
            for (block, chunk) in
                blocks.into_iter().zip(layers.chunks_mut(h as usize).zip(outlines.chunks_mut(h as usize)))
            {
                let structure = block.map(|part| {
                    let mut p = union_ex(&part);
                    rotate(&mut p, -angle);
                    p
                });
                for (l, outline) in chunk.0.iter_mut().zip(chunk.1) {
                    rotate(outline, -angle);
                    for (i, r) in [a, b].into_iter().enumerate() {
                        let here = intersection_ex(&structure[i], outline);
                        l[r] = combine(&diff_ex(&l[r], &structure[1 - i]), &here);
                    }
                }
            }
        }
    }
}
