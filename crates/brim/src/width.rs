//! Brim.cpp, compSecondMoment and configBrimWidthByVolumeGroups.
use super::*;

fn moment(p: &Polygon) -> [f64; 2] {
    let mut ring = p.clone();
    ring.set_counter_clockwise(true);
    let mut out = [0.; 2];
    let Some(mut a) = ring.points.last().copied() else { return out };
    for b in ring.points {
        let (x, y, u, v) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
        let cross = x * v - y * u;
        out[0] += (y * y + y * v + v * v) * cross / 12.;
        out[1] += (x * x + x * u + u * u) * cross / 12.;
        a = b;
    }
    out
}

struct Property {
    area: f64,
    center: [f64; 2],
    inertia: [f64; 2],
}

fn property(e: &ExPolygon) -> Option<Property> {
    let mut area = 0.;
    let mut center = [0.; 2];
    let mut inertia = [0.; 2];
    for (i, p) in e.contours().enumerate() {
        let c = p.centroid()?;
        let a = p.area();
        area += a;
        // The X moment uses distances in Y, and vice versa.
        center[0] += c.y as f64 * a;
        center[1] += c.x as f64 * a;
        let m = moment(p);
        for j in 0..2 {
            inertia[j] += if i == 0 { m[j] } else { -m[j] };
        }
    }
    for j in 0..2 {
        center[j] /= area;
        inertia[j] -= center[j] * center[j] * area;
    }
    Some(Property { area, center, inertia })
}

/// The height is the merged transformed bounding box of the group's model parts.
/// Use the shortest material thermal length in the group.
pub fn auto_width(group: &Group<'_>, adhesion: f64, speed: f64, scale: Scale) -> f64 {
    let props: Vec<_> = group.slices.iter().filter_map(property).collect();
    if props.is_empty() {
        return 0.;
    }
    let area: f64 = props.iter().map(|p| p.area).sum();
    let f = scale.factor();
    let inertia = |i: usize| {
        let center = props.iter().map(|p| p.center[i] * p.area).sum::<f64>() / area;
        props
            .iter()
            .map(|p| {
                let d = p.center[i] - center;
                p.inertia[i] + p.area * d * d
            })
            .sum::<f64>()
            * f
            * f
            * f
            * f
    };
    let b = group.slices.extents().size();
    let (x, y, h) = (b.x as f64, b.y as f64, group.height);
    let length = (x * x + y * y).sqrt() * f;
    let ratio = (h / inertia(0) * (y * f)).max(h / inertia(1) * (x * f)) * h / 1920.;
    let thermal = length * 8. / group.thermal_length.min(1250.) * h.min(30.) / 30.;
    let width = adhesion * (ratio * speed).max(thermal).min(18.).min(1.5 * length);
    if width < 5. && width < 1.5 * length { 0. } else { width.min(18.) }
}
