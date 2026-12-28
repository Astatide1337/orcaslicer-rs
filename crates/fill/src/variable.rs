//! VariableWidth.cpp conversion used for gap fill and variable-width walls.
use super::*;
use orca_toolpath::{ExtrusionEntity, ExtrusionLoop};
type Segment = (Line, [f64; 2]);

fn split((l, [a, b]): Segment, n: usize) -> Vec<Segment> {
    let d = l.vector();
    let len = l.length();
    let step = len / n as f64;
    let mut prev = (l.a, a);
    (1..=n)
        .map(|j| {
            let t = j as f64 * step;
            let (p, w) = if j == n {
                (l.b, b)
            } else {
                (
                    Point::new(
                        (l.a.x as f64 + d.x as f64 / len * t) as Coord,
                        (l.a.y as f64 + d.y as f64 / len * t) as Coord,
                    ),
                    a + t * (b - a) / len,
                )
            };
            let seg = (Line::new(prev.0, p), [prev.1, w]);
            prev = (p, w);
            seg
        })
        .collect()
}

pub fn variable_width(
    lines: &[ThickPolyline],
    role: ExtrusionRole,
    flow: Flow,
    s: Scale,
) -> Result<Vec<ExtrusionEntity>, FlowError> {
    let mut out = vec![];
    let tolerance = s.scale(0.05) as f32 as f64;
    for line in lines {
        let mut segments: Vec<_> = line.thicklines().collect();
        let mut paths = vec![];
        let mut emit = |part: &[Segment], last: bool| -> Result<(), FlowError> {
            if part.is_empty() {
                return Ok(());
            }
            let mut length = 0.;
            let mut sum = 0.;
            let mut points = Vec::with_capacity(part.len() + 1);
            for &(l, [a, b]) in part {
                length += l.length();
                // The trailing run uses only the start width of each segment.
                sum += if last { l.length() * a } else { l.length() * 0.5 * (a + b) };
                points.push(l.a)
            }
            points.push(part.last().unwrap().0.b);
            points.dedup();
            if length > s.scaled_epsilon() {
                let width =
                    (sum / length) as f32 * s.factor() as f32 + flow.height * (1. - std::f64::consts::FRAC_PI_4) as f32;
                let f = flow.with_width(width)?;
                paths.push(
                    ExtrusionAttributes { role, width: f.width, height: f.height, mm3_per_mm: f.mm3_per_mm()? }
                        .path(&Polyline::new(points)),
                )
            }
            Ok(())
        };
        let (mut lo, mut hi) = (0f64, 0f64);
        let (mut start, mut i) = (0, 0);
        while i < segments.len() {
            let (l, [a, b]) = segments[i];
            if i == 0 {
                lo = a;
                hi = a
            }
            if l.length() >= s.scaled_epsilon() {
                if (hi - b).abs().max((lo - b).abs()) > tolerance {
                    emit(&segments[start..i], false)?;
                    start = i;
                    lo = a;
                    hi = a;
                    let delta = (a - b).abs();
                    if delta > tolerance {
                        let parts = split(segments[i], (delta / tolerance).ceil() as usize);
                        segments.splice(i..=i, parts);
                        continue;
                    }
                } else {
                    lo = lo.min(a.min(b));
                    hi = hi.max(a.max(b))
                }
            }
            i += 1
        }
        emit(&segments[start..], true)?;
        if let (Some(a), Some(b)) = (paths.first(), paths.last()) {
            if a.polyline.points.first() == b.polyline.points.last() {
                out.push(ExtrusionEntity::Loop(ExtrusionLoop { paths, ..Default::default() }))
            } else {
                out.extend(paths.into_iter().map(ExtrusionEntity::Path))
            }
        }
    }
    Ok(out)
}

/// VariableWidth.cpp's per-segment conversion for Arachne perimeter paths.
pub fn thick_polyline_to_multi_path(
    line: &ThickPolyline,
    role: ExtrusionRole,
    flow: Flow,
    s: Scale,
) -> Result<Vec<orca_toolpath::ExtrusionPath>, FlowError> {
    let tolerance = s.scale(0.05) as f32 as f64;
    let mut segments: Vec<_> = line.thicklines().collect();
    let mut paths: Vec<orca_toolpath::ExtrusionPath> = vec![];
    let mut i = 0;
    while i < segments.len() {
        let (l, [a, b]) = segments[i];
        if l.length() < s.scaled_epsilon() {
            if let Some(last) = paths.last_mut() {
                *last.polyline.points.last_mut().unwrap() = l.b.with_z(0)
            } else if let Some(next) = segments.get_mut(i + 1) {
                next.0.a = l.a
            }
            i += 1;
            continue;
        }
        if (a - b).abs() > tolerance {
            let parts = split(segments[i], ((a - b).abs() / tolerance).ceil() as usize);
            segments.splice(i..=i, parts);
            continue;
        }
        let f = if role == ExtrusionRole::OverhangPerimeter && flow.bridge {
            flow
        } else {
            flow.with_width(
                a.max(b) as f32 * s.factor() as f32 + flow.height * (1. - std::f64::consts::FRAC_PI_4) as f32,
            )?
        };
        if let Some(last) = paths.last_mut()
            && s.scale((last.width - f.width).abs() as f64) <= s.scaled_epsilon() as f32 as f64
        {
            last.polyline.points.push(l.b.with_z(0));
        } else {
            paths.push(
                ExtrusionAttributes { role, width: f.width, height: f.height, mm3_per_mm: f.mm3_per_mm()? }
                    .path(&Polyline::new(vec![l.a, l.b])),
            );
        }
        i += 1;
    }
    Ok(paths)
}
