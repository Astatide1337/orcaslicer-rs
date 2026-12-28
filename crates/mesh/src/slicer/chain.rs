//! Exact connectivity passes followed by the two 2 mm gap closing passes.
use super::{Hit, Point, Polygon, Scale, sort};
use orca_geometry::ClosestPointInRadiusLookup;
use std::cmp::Reverse;
pub(super) struct Chain {
    ends: [Hit; 2],
    points: Vec<Point>,
    length: f64,
}
fn length(p: &[Point]) -> f64 {
    p.windows(2).map(|v| v[0].distance_to(v[1])).sum()
}
impl Chain {
    pub(super) fn new(ends: [Hit; 2], points: Vec<Point>) -> Self {
        Self {
            ends,
            length: length(&points),
            points,
        }
    }
    fn back(&self) -> Point {
        *self.points.last().unwrap()
    }
    fn close(&mut self, out: &mut Vec<Polygon>, positive: bool) {
        let mut p = Polygon {
            points: std::mem::take(&mut self.points),
        };
        if p.points.len() >= 3 {
            if positive {
                p.set_counter_clockwise(true);
            }
            out.push(p)
        }
    }
}
fn order(chains: &[Chain]) -> Vec<usize> {
    let mut ids: Vec<_> = (0..chains.len())
        .filter(|&i| !chains[i].points.is_empty())
        .collect();
    sort(&mut ids, |&i| Reverse(chains[i].length.to_bits()));
    ids
}
fn exact(c: &mut [Chain], out: &mut Vec<Polygon>, reverse: bool) {
    let id = |hit: Hit| {
        hit.vertex
            .map_or_else(|| -(hit.edge.unwrap() as isize), |v| v as isize)
    };
    let mut refs = Vec::new();
    for (i, s) in c.iter().enumerate() {
        refs.push((id(s.ends[0]), i, 0));
        if reverse {
            refs.push((id(s.ends[1]), i, 1))
        }
    }
    sort(&mut refs, |r| r.0);
    for i in order(c) {
        while !c[i].points.is_empty() {
            let key = id(c[i].ends[1]);
            let k = refs.partition_point(|r| r.0 < key);
            let Some(&(_, j, side)) = refs[k..]
                .iter()
                .take_while(|r| r.0 == key)
                .find(|r| r.1 != i && !c[r.1].points.is_empty())
            else {
                break;
            };
            let mut p = std::mem::take(&mut c[j].points);
            if side == 1 {
                p.reverse()
            }
            c[i].points.extend(p.into_iter().skip(1));
            c[i].length += c[j].length;
            if reverse {
                let next = c[j].ends[1 - side];
                c[i].ends[1] = next;
                if let Some(r) = refs.iter_mut().find(|r| r.1 == j && r.2 != side) {
                    *r = (id(next), i, 1)
                }
            }
            if c[i].ends[0].id() == c[i].ends[1].id() {
                c[i].points.pop();
                c[i].close(out, reverse)
            }
        }
    }
}
fn gaps(c: &mut [Chain], out: &mut Vec<Polygon>, reverse: bool, radius: i64) {
    let mut lookup = ClosestPointInRadiusLookup::new(radius);
    for chain in c.iter_mut() {
        chain.length = length(&chain.points)
    }
    let ids = order(c);
    for &i in &ids {
        lookup.insert(2 * i, c[i].points[0]);
        if reverse {
            lookup.insert(2 * i + 1, c[i].back())
        }
    }
    for i in ids {
        if c[i].points.is_empty() {
            continue;
        }
        if reverse {
            lookup.erase(2 * i + 1, c[i].back());
        }
        let mut joined = false;
        loop {
            let end = c[i].back();
            let start = c[i].points[0];
            let d = (end - start).norm_squared();
            let next = lookup
                .find_all(end)
                .filter(|&(k, dist)| k / 2 != i && dist < (radius * radius) as f64)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if d < (radius * radius) as f64
                && (!next.is_some_and(|(_, dist)| d < dist)
                    || d.sqrt() < 0.3 * length(&c[i].points))
            {
                lookup.erase(2 * i, start);
                if d == 0. {
                    c[i].points.pop();
                }
                c[i].close(out, reverse && joined);
                break;
            }
            let Some((key, _)) = next else {
                if reverse {
                    lookup.insert(2 * i + 1, end)
                }
                break;
            };
            let j = key / 2;
            lookup.erase(2 * j, c[j].points[0]);
            if reverse {
                lookup.erase(2 * j + 1, c[j].back());
            }
            let mut p = std::mem::take(&mut c[j].points);
            if key % 2 == 1 {
                p.reverse()
            }
            let skip = usize::from(p[0] == end);
            c[i].points.extend(p.into_iter().skip(skip));
            joined = true
        }
    }
}
pub(super) fn finish(c: &mut [Chain], out: &mut Vec<Polygon>, scale: Scale) {
    if c.is_empty() {
        return;
    }
    for reverse in [false, true] {
        exact(c, out, reverse)
    }
    for reverse in [false, true] {
        gaps(c, out, reverse, scale.scaled(2.))
    }
}
