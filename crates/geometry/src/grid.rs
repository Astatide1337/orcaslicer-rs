//! EdgeGrid.cpp construction and EdgeGrid.hpp traversal.
use crate::{BoundingBox, Coord, Line, Point};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridError {
    InvalidResolution,
    TooLarge,
}
#[derive(Debug)]
pub struct EdgeGrid {
    bounds: BoundingBox,
    resolution: Coord,
    rows: usize,
    cols: usize,
    cells: Vec<Vec<(usize, usize)>>,
}
impl EdgeGrid {
    /// Each stored pair is the contour and segment index after skipping short inputs.
    pub fn new(paths: &[Vec<Point>], resolution: Coord, open: bool) -> Result<Self, GridError> {
        if resolution <= 0 {
            return Err(GridError::InvalidResolution);
        }
        let mut bounds = BoundingBox::default();
        let paths = paths.iter().filter(|p| p.len() > 1);
        for path in paths.clone() {
            for &p in path {
                bounds.merge(p)
            }
        }
        bounds.offset(16.);
        let count = |lo: Coord, hi: Coord| {
            usize::try_from((hi as i128 - lo as i128 + resolution as i128 - 1) / resolution as i128)
                .map_err(|_| GridError::TooLarge)
        };
        let rows = count(bounds.min.y, bounds.max.y)?;
        let cols = count(bounds.min.x, bounds.max.x)?;
        let size = rows.checked_mul(cols).ok_or(GridError::TooLarge)?;
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(size)
            .map_err(|_| GridError::TooLarge)?;
        cells.resize_with(size, Vec::new);
        let mut grid = Self {
            bounds,
            resolution,
            rows,
            cols,
            cells,
        };
        for (i, path) in paths.enumerate() {
            for j in 0..path.len() - usize::from(open) {
                let l = Line::new(path[j], path[(j + 1) % path.len()]);
                for (row, col) in grid.cells_on_line(l) {
                    grid.cells[row * cols + col].push((i, j))
                }
            }
        }
        Ok(grid)
    }
    pub fn dimensions(&self) -> (usize, usize) {
        (self.rows, self.cols)
    }
    pub fn bounds(&self) -> BoundingBox {
        self.bounds
    }
    pub fn cell(&self, row: usize, col: usize) -> Option<&[(usize, usize)]> {
        (row < self.rows && col < self.cols).then(|| self.cells[row * self.cols + col].as_slice())
    }
    pub fn visit_box(&self, b: BoundingBox, mut visit: impl FnMut(usize, usize) -> bool) {
        let lo = b.min - self.bounds.min;
        let hi = b.max - self.bounds.min - Point::new(1, 1);
        let r = self.resolution;
        for row in (lo.y / r).max(0)..=(hi.y / r).min(self.rows as i64 - 1) {
            for col in (lo.x / r).max(0)..=(hi.x / r).min(self.cols as i64 - 1) {
                if !visit(row as usize, col as usize) {
                    return;
                }
            }
        }
    }
    pub fn cells_on_line(&self, line: Line) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        self.visit_line(line, |row, col| {
            out.push((row, col));
            true
        });
        out
    }
    pub fn visit_line(&self, line: Line, mut visit: impl FnMut(usize, usize) -> bool) {
        let a = line.a - self.bounds.min;
        let b = line.b - self.bounds.min;
        let r = self.resolution;
        let (mut x, mut y) = (a.x / r, a.y / r);
        let target = (b.x / r, b.y / r);
        let delta = b - a;
        let (dx, dy) = (delta.x.abs() as i128, delta.y.abs() as i128);
        let (sx, sy) = (delta.x.signum(), delta.y.signum());
        let gap = |v, i, step| if step > 0 { (i + 1) * r - v } else { v - i * r };
        let mut ex = gap(a.x, x, sx) as i128 * dy;
        let mut ey = gap(a.y, y, sy) as i128 * dx;
        let inside = |x: Coord, y: Coord| {
            x >= 0 && y >= 0 && (x as usize) < self.cols && (y as usize) < self.rows
        };
        if inside(x, y) && !visit(y as usize, x as usize) {
            return;
        }
        while (x, y) != target {
            // At a mixed-direction corner only the positive axis advances first.
            if ex < ey || (ex == ey && sx > 0 && sy <= 0) {
                ey -= ex;
                ex = dy * r as i128;
                x += sx
            } else if ey < ex || (ex == ey && sy > 0 && sx <= 0) {
                ex -= ey;
                ey = dx * r as i128;
                y += sy
            } else {
                ex = dy * r as i128;
                ey = dx * r as i128;
                x += sx;
                y += sy
            }
            if !inside(x, y) || !visit(y as usize, x as usize) {
                return;
            }
        }
    }
}
