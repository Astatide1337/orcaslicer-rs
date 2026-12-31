//! A coarse form of the box tree that tests eight boxes at once. It only leaves out boxes that the exact test would leave
//! out too, and gives the leaves in the same order, so whoever repeats the exact test gets the same answers faster.
use super::AabbTreeIndirect;
use crate::Vec3d;

const WIDTH: usize = 8;
const LEVELS: usize = 3;
const EMPTY: u32 = u32::MAX;
const LEAF: u32 = 1 << 31;

#[derive(Debug, Clone)]
struct Node {
    /// Smallest, then largest coordinates.
    bounds: [[[f32; WIDTH]; 3]; 2],
    /// Another node, or a leaf with the number that it has in the tree.
    next: [u32; WIDTH],
}
#[derive(Debug)]
pub(super) struct Wide {
    nodes: Vec<Node>,
    /// No coordinate is farther from zero.
    reach: f64,
}
/// Below this one component of a direction counts as zero.
const TINY: f64 = 1e-30;

impl Wide {
    pub fn new(tree: &AabbTreeIndirect<3>) -> Option<Self> {
        let root = tree.nodes.first()?.as_ref().filter(|n| n.index.is_none())?;
        let corners = root.bounds.min.into_iter().chain(root.bounds.max);
        let reach = corners.fold(0f64, |r, x| if x.is_finite() { r.max(x.abs()) } else { f64::INFINITY });
        if !(1e-6..1e9).contains(&reach) || tree.nodes.len() >= LEAF as usize {
            return None;
        }
        let mut wide = Self { nodes: vec![], reach: 2. * reach };
        wide.add(tree, 0);
        Some(wide)
    }
    /// More than all rounding to 32 bits adds up to in `leaves`: the box, the origin, their difference, the inverse and the
    /// product each move a distance by 2^-24 of twice the reach at most.
    fn margin(&self) -> f64 {
        self.reach / f64::from(1 << 20)
    }
    fn add(&mut self, tree: &AabbTreeIndirect<3>, root: usize) -> u32 {
        let own = self.nodes.len();
        self.nodes.push(Node {
            bounds: [[[f32::INFINITY; WIDTH]; 3], [[f32::NEG_INFINITY; WIDTH]; 3]],
            next: [EMPTY; WIDTH],
        });
        self.fill(tree, own, root, 0, 0);
        own as u32
    }
    fn fill(&mut self, tree: &AabbTreeIndirect<3>, own: usize, n: usize, level: usize, slot: usize) {
        let Some(node) = tree.nodes.get(n).and_then(Option::as_ref) else {
            return;
        };
        if node.index.is_none() && level < LEVELS {
            let half = WIDTH >> (level + 1);
            self.fill(tree, own, 2 * n + 1, level + 1, slot);
            self.fill(tree, own, 2 * n + 2, level + 1, slot + half);
            return;
        }
        let margin = self.margin();
        for j in 0..3 {
            self.nodes[own].bounds[0][j][slot] = (node.bounds.min[j] - margin) as f32;
            self.nodes[own].bounds[1][j][slot] = (node.bounds.max[j] + margin) as f32;
        }
        self.nodes[own].next[slot] = if node.index.is_some() { n as u32 | LEAF } else { self.add(tree, n) };
    }

    /// Calls `leaf` with the numbers of the leaves that the ray can meet before the distance that `leaf` returned last.
    /// Refuses rays for which the margin does not suffice.
    pub fn leaves(&self, origin: Vec3d, dir: Vec3d, mut leaf: impl FnMut(usize) -> f64) -> bool {
        let long = dir.iter().any(|d| d.abs() > 1e-3) && dir.iter().all(|d| d.abs() < 1e3);
        if !long || !origin.iter().all(|x| x.abs() <= self.reach) {
            return false;
        }
        let start = origin.map(|x| x as f32);
        let inv = dir.map(|d| if d.abs() < TINY { TINY.recip() as f32 } else { d.recip() as f32 });
        let near = dir.map(|d| usize::from(d <= -TINY));
        let mut limit = f32::INFINITY;
        let mut stack = [(0u32, 0f32); WIDTH * usize::BITS as usize / LEVELS];
        let mut len = 1;
        while len > 0 {
            len -= 1;
            let (n, distance) = stack[len];
            if distance > limit {
                continue;
            }
            if n & LEAF != 0 {
                limit = leaf((n ^ LEAF) as usize) as f32;
                continue;
            }
            let node = &self.nodes[n as usize];
            let mut lo = [0f32; WIDTH];
            let mut hi = [limit; WIDTH];
            for j in 0..3 {
                let (a, b) = (&node.bounds[near[j]][j], &node.bounds[1 - near[j]][j]);
                for i in 0..WIDTH {
                    let x = (a[i] - start[j]) * inv[j];
                    let y = (b[i] - start[j]) * inv[j];
                    lo[i] = if x > lo[i] { x } else { lo[i] };
                    hi[i] = if y < hi[i] { y } else { hi[i] };
                }
            }
            for i in (0..WIDTH).rev() {
                if lo[i] <= hi[i] && node.next[i] != EMPTY {
                    stack[len] = (node.next[i], lo[i]);
                    len += 1;
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial::{Aabb, ray_box};

    /// Against all boxes, one by one, for soups of triangles with many equal coordinates.
    #[test]
    fn no_box_of_the_exact_test_is_left_out() {
        let mut state = 7u64;
        let mut random = move || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 33) as f64 / f64::from(1u32 << 31)
        };
        for round in 0..300 {
            let size = [1e-3, 1., 100., 1e6][round % 4];
            let grid = [0., 4., 32.][round % 3];
            let mut at = |s: f64| {
                let x = random() * 2. - 1.;
                s * if grid > 0. { (x * grid).round() / grid } else { x }
            };
            let count = 2 + round;
            let boxes: Vec<_> = (0..count)
                .map(|_| {
                    let min: Vec3d = std::array::from_fn(|_| at(size));
                    let max = min.map(|x| x + at(size / 9.).abs());
                    (Aabb { min, max }, min)
                })
                .collect();
            let tree = AabbTreeIndirect::with_precision(&boxes, false);
            let wide = Wide::new(&tree).unwrap();
            for _ in 0..200 {
                let origin: Vec3d = std::array::from_fn(|_| at(1.2 * size));
                let dir: Vec3d = std::array::from_fn(|_| at(1.));
                let inv = dir.map(|d| 1. / d);
                let exact = |n: usize| ray_box(tree.nodes[n].as_ref().unwrap().bounds, origin, inv, f64::INFINITY);
                let mut found = vec![];
                if !wide.leaves(origin, dir, |n| {
                    found.push(n);
                    f64::INFINITY
                }) {
                    assert!(dir.iter().all(|d| d.abs() < 1e-3) || origin.iter().any(|x| x.abs() > wide.reach));
                    continue;
                }
                found.retain(|&n| exact(n));
                let mut expected = vec![];
                let mut stack = vec![0];
                while let Some(n) = stack.pop() {
                    if let Some(node) = &tree.nodes[n]
                        && exact(n)
                    {
                        if node.index.is_some() { expected.push(n) } else { stack.extend([2 * n + 2, 2 * n + 1]) }
                    }
                }
                assert_eq!(found, expected);
            }
        }
    }
}
