//! Loop seam placement and scarf extrusion in ExtrusionEntity.cpp.
use crate::{ExtrusionLoop, ExtrusionPath, ExtrusionRole};
use orca_geometry::*;

impl ExtrusionLoop {
    pub fn reverse(&mut self) {
        for p in &mut self.paths {
            p.reverse()
        }
        self.paths.reverse()
    }
    pub fn set_counter_clockwise(&mut self, ccw: bool) -> bool {
        let reverse = self.polygon().is_counter_clockwise() != ccw;
        if reverse {
            self.reverse()
        }
        reverse
    }
    pub fn closest_path_and_point(&self, q: Point, prefer_non_overhang: bool) -> Option<(usize, usize, Point)> {
        let mut best = None;
        let mut score = (true, f64::MAX);
        for (i, path) in self.paths.iter().enumerate() {
            let target = q.with_z(0);
            let mut min = f64::MAX;
            let mut foot = None;
            for (j, line) in path.polyline.lines().enumerate() {
                let p = target.projection_onto(line);
                let d = (p - target).norm_squared();
                if d < min {
                    min = d;
                    foot = Some((j, p.xy()))
                }
            }
            if let Some((j, p)) = foot {
                let key = (prefer_non_overhang && path.role.is_bridge(), (q - p).norm_squared());
                if key < score {
                    best = Some((i, j, p));
                    score = key
                }
            }
        }
        best
    }
    pub fn split_at(&mut self, q: Point, prefer_non_overhang: bool, eps: f64, scale: Scale) -> bool {
        let Some((i, j, mut p)) = self.closest_path_and_point(q, prefer_non_overhang) else { return false };
        let path = &self.paths[i];
        let a = path.polyline.points[j].xy();
        let b = path.polyline.points[j + 1].xy();
        let nearest = if (q - a).norm_squared() < (q - b).norm_squared() { a } else { b };
        if (q - nearest).norm_squared() < eps * eps {
            p = nearest
        }
        let Some((a, mut b)) = path.polyline.split_at(p) else { return false };
        // Splitting an arc moves the point onto it.
        p = if a.points.len() > 1 { a.points[a.points.len() - 1] } else { b.points[0] }.xy();
        if self.paths.len() == 1 {
            self.paths[0].polyline = if b.points.len() < 2 {
                a
            } else {
                b.append(a);
                b
            };
        } else {
            let parts = [a, b]
                .into_iter()
                .filter(|l| l.points.len() > 1)
                .map(|l| {
                    let mut part = ExtrusionPath::new(l, path.role, path.mm3_per_mm, path.width, path.height);
                    part.z_contoured = path.z_contoured;
                    part
                })
                .collect::<Vec<_>>();
            self.paths.splice(i..=i, parts);
        }
        self.split_at_vertex(p, scale.scale(0.001))
    }
    pub fn is_smooth(&self, threshold: f64, arm: f64, scale: Scale) -> bool {
        let pts = self.polygon().points;
        let n = pts.len();
        if n == 0 {
            return false;
        }
        let mut lengths: Vec<_> = pts
            .iter()
            .zip(pts.iter().cycle().skip(1))
            .map(|(a, b)| {
                let dx = scale.unscaled(a.x) - scale.unscaled(b.x);
                let dy = scale.unscaled(a.y) - scale.unscaled(b.y);
                (dx * dx + dy * dy).sqrt() as f32
            })
            .collect();
        lengths[n - 1] = lengths[n - 1].max(0.1);
        let (mut prev, mut next) = (0, 0);
        let (mut left, mut right) = (0f32, 0f32);
        while (left as f64) < arm {
            prev = (prev + n - 1) % n;
            left += lengths[prev]
        }
        for i in 0..n {
            while (left - lengths[prev]) as f64 > arm {
                left -= lengths[prev];
                prev = (prev + 1) % n
            }
            while (right as f64) < arm {
                right += lengths[next];
                next = (next + 1) % n
            }
            let (a, b) = (pts[prev] - pts[i], pts[next] - pts[i]);
            if a.cross(b).atan2(a.dot(b)).abs() < threshold {
                return false;
            }
            left += lengths[i];
            right -= lengths[i];
        }
        true
    }
}

fn trim(paths: &mut Vec<ExtrusionPath>, tolerance: f64) {
    for front in [true, false] {
        while !paths.is_empty() {
            let i = if front { 0 } else { paths.len() - 1 };
            let p = &mut paths[i].polyline;
            let n = p.points.len();
            if n < 2 {
                break;
            }
            let (a, b) = if front { (0, 1) } else { (n - 1, n - 2) };
            let seam = p.points[a];
            if seam.distance_to(p.points[b]) >= tolerance {
                break;
            }
            if n > 2 {
                p.points.remove(b);
                p.fitting_result.clear()
            } else if paths.len() > 1 {
                paths.remove(i);
                let p = if front { &mut paths[0].polyline } else { &mut paths.last_mut().unwrap().polyline };
                let j = if front { 0 } else { p.points.len() - 1 };
                p.points[j] = seam;
                p.fitting_result.clear();
            } else {
                break;
            }
        }
    }
}

fn split_slope(p: &Polyline3, length: f64, segment: f64, s: Scale) -> (Polyline3, Polyline3) {
    let snap = (0.5 * segment).min(s.scale(1.));
    let mut acc = 0.;
    for (i, line) in p.lines().enumerate() {
        let end = acc + line.length();
        if end >= length {
            if end - length < snap {
                if length >= s.scaled_epsilon() && i + 2 < p.points.len() {
                    let a = line.a.lerp(line.b, (length - acc) / line.length());
                    let b = p.points[i + 2];
                    if Line3::new(a, b).distance_to_squared(line.b).sqrt() <= s.scale(0.05) {
                        let slope = p.split_at_length(length, s).unwrap().0;
                        let mut flat = p.split_at_index(i + 2).unwrap().1;
                        flat.prepend_point(*slope.points.last().unwrap());
                        return (slope, flat);
                    }
                }
                return p.split_at_index(i + 1).unwrap();
            }
            break;
        }
        acc = end;
    }
    p.split_at_length(length, s).unwrap()
}
fn subdivide(line: Line3, limit: f64, points: &mut Vec<Point3>) {
    if line.length() <= limit {
        points.push(line.b);
        return;
    }
    let m = line.midpoint();
    subdivide(Line3::new(line.a, m), limit, points);
    subdivide(Line3::new(m, line.b), limit, points);
}
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    (1. - t) * a + t * b
}

#[derive(Clone, Copy, Debug)]
pub struct Slope {
    pub z_ratio: f64,
    pub e_ratio: f64,
}
#[derive(Clone, Debug)]
pub struct ExtrusionPathSloped {
    pub path: ExtrusionPath,
    pub begin: Slope,
    pub end: Slope,
}
impl ExtrusionPathSloped {
    pub fn interpolate(&self, t: f64) -> Slope {
        Slope {
            z_ratio: lerp(self.begin.z_ratio, self.end.z_ratio, t),
            e_ratio: lerp(self.begin.e_ratio, self.end.e_ratio, t),
        }
    }
    pub fn is_flat(&self) -> bool {
        is_approx(self.begin.z_ratio, self.end.z_ratio, EPSILON)
    }
}
#[derive(Clone, Debug, Default)]
pub struct ExtrusionLoopSloped {
    pub starts: Vec<ExtrusionPathSloped>,
    pub paths: Vec<ExtrusionPath>,
    pub ends: Vec<ExtrusionPathSloped>,
}
impl ExtrusionLoopSloped {
    /// Length is in mm, gap and maximum segment length are scaled.
    pub fn new(paths: &mut Vec<ExtrusionPath>, gap: f64, length: f64, segment: f64, start: f64, s: Scale) -> Self {
        // The original halves shorter lines without end.
        let segment = segment.max(2.);
        trim(paths, s.scale(0.05));
        let length = length.min(paths.iter().fold(0., |a, p| a + p.length() * s.factor()));
        let mut out = Self::default();
        let mut remaining = length;
        let mut begin = start;
        for path in paths.iter() {
            if remaining <= 0. {
                out.paths.push(path.clone());
                continue;
            }
            let len = path.length() * s.factor();
            let (poly, mut end) = if len > remaining {
                let (slope, flat) = split_slope(&path.polyline, s.scale(remaining), segment, s);
                if flat.points.len() > 1 {
                    out.paths.push(ExtrusionPath { polyline: flat, ..path.clone() })
                }
                remaining = 0.;
                (slope, 1.)
            } else {
                remaining -= len;
                (path.polyline.clone(), lerp(1., start, remaining / length))
            };
            let mut pts = vec![poly.points[0]];
            for line in poly.lines() {
                subdivide(line, segment, &mut pts)
            }
            let mut detailed = Polyline3::new(pts);
            out.starts.push(ExtrusionPathSloped {
                path: ExtrusionPath { polyline: detailed.clone(), ..path.clone() },
                begin: Slope { z_ratio: begin, e_ratio: begin },
                end: Slope { z_ratio: end, e_ratio: end },
            });
            let next = end;
            if is_approx(end, 1., EPSILON) && gap > 0. {
                let len = detailed.length();
                if len > gap {
                    detailed = detailed.split_at_length(len - gap, s).unwrap().0;
                    end = lerp(begin, end, (len - gap) / len)
                } else {
                    detailed.points.clear()
                }
            }
            if !detailed.points.is_empty() {
                out.ends.push(ExtrusionPathSloped {
                    path: ExtrusionPath { polyline: detailed, ..path.clone() },
                    begin: Slope { z_ratio: 1., e_ratio: 1. - begin },
                    end: Slope { z_ratio: 1., e_ratio: 1. - end },
                })
            }
            begin = next;
        }
        out
    }
    pub fn all_paths(&self) -> impl Iterator<Item = &ExtrusionPath> {
        self.starts.iter().map(|p| &p.path).chain(&self.paths).chain(self.ends.iter().map(|p| &p.path))
    }
    pub fn slope_path_length(&self, s: Scale) -> f64 {
        self.starts.iter().fold(0., |a, p| a + p.path.length() * s.factor())
    }
    pub fn clip_slope(&mut self, d: f64, s: Scale) {
        let mut left = d;
        while left > 0.
            && let Some(p) = self.ends.last_mut()
        {
            let len = p.path.length();
            if len > left {
                p.path.polyline.clip_end(left);
                break;
            }
            self.ends.pop();
            left -= len;
        }
        let mut left = if self.paths.first().is_some_and(|p| p.role == ExtrusionRole::Perimeter) {
            s.scale(self.slope_path_length(s)) * 0.4
        } else {
            d * 2.
        };
        if d <= 0. {
            return;
        }
        while let Some(p) = self.starts.first_mut() {
            let len = p.path.length();
            if len > left {
                p.path.polyline.reverse();
                p.path.polyline.clip_end(left);
                p.path.polyline.reverse();
                break;
            }
            self.starts.remove(0);
            left -= len;
        }
    }
}
