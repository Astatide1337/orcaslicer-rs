//! admesh/connect.cpp, normals.cpp, util.cpp and shared.cpp.
use super::{Facet, IndexedTriangleSet, Vec3f, cross, sub};
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct Link {
    face: usize,
    edge: usize,
    same: bool,
}
type Links = [Option<Link>; 3];
fn unit(v: Vec3f) -> Vec3f {
    let [x, y, z] = v.map(f64::from);
    let length = (x * x + y * y + z * z).sqrt();
    if length < 1e-12 {
        [0.; 3]
    } else {
        v.map(|a| a * (1. / length) as f32)
    }
}
fn normal([a, b, c]: [Vec3f; 3]) -> Vec3f {
    unit(cross(sub(b, a), sub(c, a)))
}
fn dot([x, y, z]: Vec3f, [a, b, c]: Vec3f) -> f32 {
    x * a + y * b + z * c
}
fn negative_volume(facets: &[Facet]) -> bool {
    let Some(first) = facets.first() else {
        return false;
    };
    let mut volume = 0.;
    for f in facets {
        let n = normal(f.v);
        let height = dot(n, sub(f.v[0], first.v[0]));
        let sum = std::array::from_fn(|i| {
            let (j, k) = ((i + 1) % 3, (i + 2) % 3);
            let term = |a: Vec3f, b: Vec3f| a[j] as f64 * b[k] as f64 - a[k] as f64 * b[j] as f64;
            let [a, b, c] = f.v;
            (term(a, b) + term(b, c) + term(c, a)) as f32
        });
        let area = 0.5 * dot(n, sum);
        volume += area * height / 3.;
    }
    volume < 0.
}
fn reverse(facets: &mut [Facet], links: &mut [Links], i: usize) {
    facets[i].v.swap(0, 1);
    links[i].swap(1, 2);
    for k in 0..3 {
        if let Some(mut l) = links[i][k] {
            l.same = !l.same;
            links[i][k] = Some(l);
            links[l.face][l.edge] = Some(Link {
                face: i,
                edge: k,
                same: l.same,
            });
        }
    }
}
fn orient(facets: &mut [Facet], links: &mut [Links]) {
    let mut done = vec![false; facets.len()];
    let mut reversed = vec![];
    for seed in 0..facets.len() {
        if done[seed] {
            continue;
        }
        let f = facets[seed];
        let n = normal(f.v);
        let input = unit(f.normal);
        let matches = |v: Vec3f| sub(n, v).iter().all(|x| x.abs() < 0.001);
        if !matches(f.normal) && !matches(input) && matches(input.map(|v| -v)) {
            reverse(facets, links, seed);
            reversed.push(seed)
        }
        let mut stack = vec![seed];
        while let Some(i) = stack.pop() {
            done[i] = true;
            for l in links[i].into_iter().flatten() {
                if l.same {
                    if done[l.face] {
                        for j in reversed.into_iter().rev() {
                            reverse(facets, links, j)
                        }
                        return;
                    }
                    reverse(facets, links, l.face);
                    reversed.push(l.face)
                }
                if !done[l.face] {
                    stack.push(l.face)
                }
            }
        }
    }
}
/// Follow the fan from a corner across its incoming or outgoing edge.
fn next(
    links: &[Links],
    face: usize,
    vertex: usize,
    outgoing: bool,
) -> Option<(usize, usize, bool)> {
    let l = links[face][if outgoing { vertex } else { (vertex + 2) % 3 }]?;
    let direction = outgoing ^ l.same;
    Some((l.face, (l.edge + usize::from(direction)) % 3, direction))
}
fn change_vertex(
    facets: &mut [Facet],
    links: &[Links],
    start: usize,
    corner: usize,
    edge: usize,
    value: Vec3f,
) {
    let (mut i, mut j, mut out) = (start, corner, corner != edge);
    for _ in 0..facets.len() {
        facets[i].v[j] = value;
        let Some(step) = next(links, i, j, out) else {
            break;
        };
        (i, j, out) = step;
        if i == start {
            break;
        }
    }
}
fn connect(facets: &mut [Facet], links: &mut [Links], min: Vec3f, tolerance: Option<f32>) {
    let mut pending = HashMap::<[[u32; 3]; 2], Vec<(usize, usize, bool)>>::new();
    for i in 0..facets.len() {
        let vertices = facets[i].v;
        for j in 0..3 {
            if links[i][j].is_some() {
                continue;
            }
            let a = vertices[j];
            let b = vertices[(j + 1) % 3];
            let (key, backwards) = if let Some(t) = tolerance {
                let grid = |v| sub(v, min).map(|x| (x / t) as i32);
                let (a, b) = (grid(a), grid(b));
                if a == b {
                    continue;
                }
                ([a, b].map(|p| p.map(|x| x as u32)), a > b)
            } else {
                (
                    [a, b].map(|p| p.map(|x| if x == 0. { 0 } else { x.to_bits() })),
                    a > b,
                )
            };
            let key = if backwards { [key[1], key[0]] } else { key };
            let bucket = pending.entry(key).or_default();
            let Some(pos) = bucket.iter().position(|e| e.0 != i) else {
                bucket.push((i, j, backwards));
                continue;
            };
            let (other, k, rev) = bucket.remove(pos);
            let same = backwards == rev;
            links[i][j] = Some(Link {
                face: other,
                edge: k,
                same,
            });
            links[other][k] = Some(Link {
                face: i,
                edge: j,
                same,
            });
            if tolerance.is_some() {
                for end in [false, true] {
                    let a = (j + usize::from(backwards ^ end)) % 3;
                    let b = (k + usize::from(rev ^ end)) % 3;
                    let value = facets[i].v[a];
                    if facets[other].v[b] != value {
                        change_vertex(facets, links, other, b, k, value)
                    }
                }
            }
        }
    }
}
fn degenerate(f: &Facet) -> bool {
    let [a, b, c] = f.v;
    a == b || b == c || a == c
}
fn remove(facets: &mut Vec<Facet>, links: &mut Vec<Links>, i: usize) {
    facets.swap_remove(i);
    links.swap_remove(i);
    if i < links.len() {
        for l in links[i].into_iter().flatten() {
            if let Some(back) = &mut links[l.face][l.edge] {
                back.face = i
            }
        }
    }
}
fn cleanup(facets: &mut Vec<Facet>, links: &mut Vec<Links>) {
    let mut i = 0;
    while i < facets.len() {
        let [a, b, c] = facets[i].v;
        if !degenerate(&facets[i]) {
            i += 1;
            continue;
        }
        let k = if a == b && b == c {
            links[i].iter().position(Option::is_none).unwrap_or(2)
        } else if a == b {
            0
        } else if b == c {
            1
        } else {
            2
        };
        let l = links[i][(k + 1) % 3];
        let r = links[i][(k + 2) % 3];
        for (x, y) in [(l, r), (r, l)] {
            if let Some(x) = x {
                links[x.face][x.edge] = y.filter(|v| v.face != x.face).map(|mut v| {
                    v.same ^= x.same;
                    v
                })
            }
        }
        if let Some(z) = links[i][k] {
            links[z.face][z.edge] = None
        }
        remove(facets, links, i);
    }
    i = 0;
    while i < links.len() {
        if links[i].iter().all(Option::is_none) {
            remove(facets, links, i)
        } else {
            i += 1
        }
    }
}
fn repair(facets: &mut Vec<Facet>) -> Vec<Links> {
    let mut min = [f32::MAX; 3];
    let mut max = [f32::MIN; 3];
    for p in facets.iter().flat_map(|f| f.v) {
        for j in 0..3 {
            min[j] = min[j].min(p[j]);
            max[j] = max[j].max(p[j])
        }
    }
    let mut i = 0;
    while i < facets.len() {
        if degenerate(&facets[i]) {
            facets.swap_remove(i);
        } else {
            i += 1
        }
    }
    let mut links = vec![[None; 3]; facets.len()];
    connect(facets, &mut links, min, None);
    let open = |edges: &[Links]| edges.iter().flatten().any(Option::is_none);
    if open(&links) {
        let mut t = f32::MAX;
        for f in facets.iter() {
            for j in 0..3 {
                let [x, y, z] = sub(f.v[j], f.v[(j + 1) % 3]).map(f32::abs);
                t = t.min(x.max(y.max(z)))
            }
        }
        let inc = crate::squared_norm(sub(max, min)).sqrt() / 10000.;
        for _ in 0..2 {
            if !open(&links) {
                break;
            }
            if t > 0. {
                connect(facets, &mut links, min, Some(t))
            }
            t += inc
        }
        if open(&links) {
            cleanup(facets, &mut links)
        }
    }
    orient(facets, &mut links);
    if negative_volume(facets) {
        for i in 0..facets.len() {
            reverse(facets, &mut links, i)
        }
    }
    links
}
pub(super) fn indexed(mut facets: Vec<Facet>, fix: bool) -> IndexedTriangleSet {
    let links = if fix {
        repair(&mut facets)
    } else {
        vec![[None; 3]; facets.len()]
    };
    let mut vertices = Vec::new();
    let mut indices = vec![[usize::MAX; 3]; facets.len()];
    let mut visited = vec![0; facets.len()];
    for i in 0..facets.len() {
        for j in 0..3 {
            if indices[i][j] != usize::MAX {
                continue;
            }
            vertices.push(facets[i].v[j]);
            let stamp = vertices.len();
            for direction in [false, true] {
                let (mut face, mut corner, mut outgoing) = (i, j, direction);
                loop {
                    indices[face][corner] = stamp - 1;
                    visited[face] = stamp;
                    let Some(step) = next(&links, face, corner, outgoing) else {
                        break;
                    };
                    (face, corner, outgoing) = step;
                    if visited[face] == stamp {
                        break;
                    }
                }
            }
        }
    }
    IndexedTriangleSet {
        vertices,
        indices,
        properties: vec![Default::default(); facets.len()],
    }
}
