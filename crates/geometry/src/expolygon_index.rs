//! Point addressing for nested contours and holes.

use crate::ExPolygon;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExPolygonPoint {
    pub shape: usize,
    pub ring: usize,
    pub point: usize,
}

impl ExPolygonPoint {
    pub fn hole(self) -> Option<usize> {
        self.ring.checked_sub(1)
    }
}

/// Flattens expanded polygons in shape, contour, hole, then vertex order.
pub struct ExPolygonIndices {
    offsets: Vec<Vec<usize>>,
    count: usize,
}

impl ExPolygonIndices {
    pub fn new(shapes: &[ExPolygon]) -> Option<Self> {
        let mut offsets = Vec::with_capacity(shapes.len());
        let mut count = 0usize;
        for shape in shapes {
            if shape.contour.points.is_empty() {
                return None;
            }
            let mut rings = Vec::with_capacity(shape.holes.len() + 1);
            for polygon in std::iter::once(&shape.contour).chain(&shape.holes) {
                rings.push(count);
                count = count.checked_add(polygon.points.len())?;
            }
            offsets.push(rings);
        }
        Some(Self { offsets, count })
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn flatten(&self, id: ExPolygonPoint) -> Option<usize> {
        let start = *self.offsets.get(id.shape)?.get(id.ring)?;
        let index = start.checked_add(id.point)?;
        (index < self.count).then_some(index)
    }

    pub fn resolve(&self, index: usize) -> Option<ExPolygonPoint> {
        if index >= self.count {
            return None;
        }
        let shape = locate(&self.offsets, index, |rings| rings[0]);
        let rings = &self.offsets[shape];
        let ring = locate(rings, index, |offset| *offset);
        Some(ExPolygonPoint { shape, ring, point: index - rings[ring] })
    }

    pub fn is_last(&self, id: ExPolygonPoint) -> Option<bool> {
        Some(self.flatten(id)? + 1 == self.end(id))
    }

    fn end(&self, id: ExPolygonPoint) -> usize {
        self.offsets[id.shape]
            .get(id.ring + 1)
            .copied()
            .or_else(|| self.offsets.get(id.shape + 1).map(|shape| shape[0]))
            .unwrap_or(self.count)
    }
}

fn locate<T>(offsets: &[T], index: usize, start: impl Fn(&T) -> usize) -> usize {
    let lower = offsets[1..].partition_point(|item| start(item) < index) + 1;
    if offsets.get(lower).is_some_and(|item| start(item) == index) { lower } else { lower - 1 }
}
