//! Assimp TriangulateProcess runs after PretransformVertices.
use super::{Result, bad};

// Assimp chooses a fan at the reflex corner of a concave quad after
// applying node transformations and winding reversal. Convex quads start at the first corner.
fn quad_start(points: [[f32; 3]; 4]) -> usize {
    for i in 0..4 {
        let direction = |step: usize| {
            let delta: [f32; 3] = std::array::from_fn(|k| points[(i + step) % 4][k] - points[i][k]);
            let length = delta.iter().map(|x| x * x).sum::<f32>().sqrt();
            if length == 0. { delta } else { delta.map(|v| v * (1. / length)) }
        };
        let diagonal = direction(2);
        let angle = |edge: [f32; 3]| edge.iter().zip(diagonal).map(|(x, y)| x * y).sum::<f32>().acos();
        if angle(direction(3)) + angle(direction(1)) > std::f32::consts::PI {
            return i;
        }
    }
    0
}
pub(super) fn triangulate(
    vertices: &[[f32; 3]],
    mirror: bool,
    budget: &mut usize,
    mut emit: impl FnMut([usize; 3]),
) -> Result<()> {
    let n = vertices.len();
    let corner = |i: usize| if mirror { n - 1 - i } else { i };
    if n <= 4 {
        let start = if n == 4 { quad_start(std::array::from_fn(|i| vertices[corner(i)])) } else { 0 };
        for step in 1..n - 1 {
            emit([start, (start + step) % n, (start + step + 1) % n].map(corner));
        }
        return Ok(());
    }
    let points = project(vertices, corner);
    let mut last = None;
    let mut push = |mut tri: [usize; 3]| {
        // NGONEncoder rotates adjacent triangles with the same leading
        // index so an ordinary ear cannot be mistaken for part of a quad.
        if last == Some(tri[0]) {
            tri.rotate_right(1);
        }
        last = Some(tri[0]);
        emit(tri.map(corner));
    };
    let mut remaining: Vec<_> = (0..n).collect();
    let mut cursor = 0;
    let mut wraps = 0;
    while remaining.len() > 3 {
        let len = remaining.len();
        let next = (cursor + 1) % len;
        if next == 0 {
            wraps += 1;
            if wraps == 2 {
                return Ok(());
            }
        }
        let tri = [remaining[(cursor + len - 1) % len], remaining[cursor], remaining[next]];
        *budget = budget.checked_sub(n).ok_or_else(bad)?;
        if ear(tri.map(|i| points[i]), &points) {
            push(tri);
            remaining.remove(cursor);
            cursor %= remaining.len();
            wraps = 0;
        } else {
            cursor = next;
        }
    }
    push([remaining[0], remaining[1], remaining[2]]);
    Ok(())
}

fn project(vertices: &[[f32; 3]], corner: impl Fn(usize) -> usize) -> Vec<[f32; 2]> {
    let n = vertices.len();
    let mut normal = [0f32; 3];
    for i in 0..n {
        let a = vertices[corner(i)];
        let b = vertices[corner((i + 1) % n)];
        let c = vertices[corner((i + 2) % n)];
        for (k, sum) in normal.iter_mut().enumerate() {
            let j = (k + 2) % 3;
            *sum += b[(k + 1) % 3] * (c[j] - a[j]);
        }
    }
    let [x, y, z] = normal.map(f32::abs);
    let axis = if x > y && x > z {
        0
    } else if y >= x && y > z {
        1
    } else {
        2
    };
    let mut axes = [(axis + 1) % 3, (axis + 2) % 3];
    if normal[axis] < 0. {
        axes.reverse();
    }
    (0..n).map(|i| axes.map(|k| vertices[corner(i)][k])).collect()
}

fn left(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> i8 {
    let [x, y] = a.map(f64::from);
    let [u, v] = b.map(f64::from);
    let [r, s] = p.map(f64::from);
    let area = 0.5 * (x * (v - s) + r * (y - v) + u * (s - y));
    if area.abs() < f64::from(1e-6f32) {
        0
    } else if area > 0. {
        1
    } else {
        -1
    }
}

fn ear([a, b, c]: [[f32; 2]; 3], points: &[[f32; 2]]) -> bool {
    if left(a, c, b) > 0 {
        return false;
    }
    let unit = |[x, y]: [f32; 2]| {
        let (x, y) = (x - b[0], y - b[1]);
        let len = (x * x + y * y).sqrt();
        [x / len, y / len]
    };
    let [x, y] = unit(a);
    let [u, v] = unit(c);
    if ((x * u + y * v).abs() - 1.).abs() < 1e-6 {
        return false;
    }
    // PolyTools.h checks every original corner, even those already clipped.
    !points
        .iter()
        .any(|&p| p != a && p != b && p != c && left(a, b, p) >= 0 && left(b, c, p) >= 0 && left(c, a, p) >= 0)
}

#[test]
fn an_exhausted_ear_budget_fails_the_import() {
    let pentagon = [[0., 0., 0.], [2., 0., 0.], [2., 1., 0.], [1., 2., 0.], [0., 1., 0.]];
    let mut budget = 4;
    assert!(triangulate(&pentagon, false, &mut budget, |_| panic!("no triangle expected")).is_err());
}
