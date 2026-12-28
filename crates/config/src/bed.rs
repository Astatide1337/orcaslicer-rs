//! Bed placement and exclusion rules (PrintConfig.cpp).
use crate::static_config::PrintConfig;
use crate::{
    DynamicConfig, Value,
    enums::{BedExcludeVolumeMode as Mode, BeltRotationAxis, FilamentMapMode},
};
use orca_geometry::{Point, Polygon, Scale, diff, intersection, make_counter_clockwise};
#[derive(Debug, Clone, PartialEq)]
pub struct BedExcludeRegion {
    pub polygon: Vec<[i32; 2]>,
    pub z_min: f64,
    pub z_max: f64,
    pub collision: bool,
    pub has_z_range: bool,
}
fn scale(v: f64) -> i32 {
    (v / 1e-6).round() as i32
}
// Polygon::area starts with the edge from the last point to the first.
fn twice_area(points: &[[i32; 2]]) -> f64 {
    let Some(mut previous) = points.last().copied() else { return 0. };
    let mut area = 0.;
    for &point in points {
        area += previous[0] as f64 * point[1] as f64 - previous[1] as f64 * point[0] as f64;
        previous = point;
    }
    area
}

fn polygon(points: &[[f64; 2]], legacy: bool) -> Option<Vec<[i32; 2]>> {
    if points.len() < 3 {
        return None;
    }
    let mut p: Vec<_> = points.iter().map(|v| v.map(scale)).collect();
    let area = twice_area(&p);
    if area == 0. && !legacy {
        return None;
    }
    if area < 0. {
        p.reverse()
    }
    Some(p)
}
pub fn is_bed_exclusion_volume_syntax(s: &str) -> bool {
    s.contains('|') || s.contains("..") && s.contains(';')
}
fn number(s: &str) -> Option<f64> {
    s.trim_ascii().parse::<f64>().ok().filter(|x| x.is_finite())
}
fn specs(s: &str) -> impl Iterator<Item = &str> {
    s.split(['|', '\n']).map(str::trim_ascii).filter(|s| !s.is_empty())
}
fn region(spec: &str, h: f64) -> Option<BedExcludeRegion> {
    let mut z_min = 0.;
    let mut z_max = h;
    let mut has_z_range = false;
    let mut field = "";
    for f in spec.split(';').map(str::trim_ascii).filter(|s| !s.is_empty()) {
        if let Some((a, b)) = f.split_once("..")
            && !f.contains('x')
        {
            z_min = if a.trim_ascii().is_empty() { 0. } else { number(a)?.clamp(0., h) };
            z_max = if b.trim_ascii().is_empty() { h } else { number(b)?.clamp(0., h) };
            if z_min >= z_max {
                return None;
            }
            has_z_range = true;
        } else {
            field = match f.split_once('=') {
                Some((k, v)) if k.eq_ignore_ascii_case("points") || k.eq_ignore_ascii_case("polygon") => v,
                _ => f,
            };
        }
    }
    if z_min >= z_max {
        return None;
    }
    let points = field
        .split(',')
        .map(|p| {
            let (x, y) = p.split_once('x')?;
            Some([number(x)?, number(y)?])
        })
        .collect::<Option<Vec<_>>>()?;
    Some(BedExcludeRegion { polygon: polygon(&points, false)?, z_min, z_max, collision: true, has_z_range })
}
pub fn is_valid_bed_exclude_volumes_string(s: &str, h: f64) -> bool {
    s.is_empty() || specs(s).next().is_some() && specs(s).all(|p| region(p, h.max(0.)).is_some())
}
pub fn bed_exclusion_extruder_for_filament(
    i: usize,
    map: &[i32],
    mode: FilamentMapMode,
    bambu: bool,
    resolved: bool,
    n: usize,
) -> Option<usize> {
    let fallback = (i < n).then_some(i);
    if mode < FilamentMapMode::Manual {
        if bambu && !resolved {
            return None;
        }
        if !bambu && i < n {
            return fallback;
        }
    }
    map.get(i).copied().filter(|v| *v > 0 && *v as usize <= n).map(|v| v as usize - 1).or(fallback)
}
const PER: &str = "extruder_bed_exclude_volumes";
const SHARED: &str = "bed_exclude_volumes";
impl DynamicConfig {
    /// The whole printable area, without intersecting extruder reach polygons.
    pub fn get_bed_shape(&self) -> Vec<[i32; 2]> {
        // to_points casts directly, unlike the rounding Point constructor used for exclusions.
        let point = |v: [f64; 2]| v.map(|x| (x / 1e-6) as i32);
        if !self.has("printable_area") {
            return match self.get("center").map(|o| &o.value) {
                Some(Value::Point(p)) => vec![point(*p)],
                _ => vec![],
            };
        }
        let mut p: Vec<_> = self.points("printable_area").iter().copied().map(point).collect();
        if twice_area(&p) < 0. {
            p.reverse()
        }
        p
    }
    pub fn get_bed_excluded_regions_for_extruder(&self, id: usize) -> Vec<BedExcludeRegion> {
        self.get_bed_excluded_regions_by_extruder().into_iter().nth(id).unwrap_or_default()
    }
    fn bed_mode(&self) -> Mode {
        self.enumeration("bed_exclude_volume_mode").unwrap_or(Mode::Shared)
    }
    pub fn has_bed_exclude_volumes(&self) -> bool {
        if self.bed_mode() == Mode::PerExtruder {
            self.strings(PER).unwrap_or_default().iter().any(|s| !s.trim_ascii().is_empty())
        } else {
            !self.string(SHARED).unwrap_or_default().trim_ascii().is_empty()
        }
    }
    pub fn active_bed_exclude_volume_mode(&self) -> Mode {
        if self.has_bed_exclude_volumes() { self.bed_mode() } else { Mode::Shared }
    }
    pub fn append_bed_exclude_volumes(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let append = |v: &mut String| {
            if !v.is_empty() {
                v.push('|')
            }
            v.push_str(s)
        };
        if self.bed_mode() == Mode::PerExtruder {
            let mut v = self.strings(PER).unwrap_or_default().to_vec();
            let n = self.floats("nozzle_diameter").unwrap_or_default().len().max(1);
            v.resize(n.max(v.len()), String::new());
            v[..n].iter_mut().for_each(append);
            self.insert(PER, Value::Strings(v))
        } else {
            let mut v = self.string(SHARED).unwrap_or_default().to_owned();
            append(&mut v);
            self.insert(SHARED, Value::String(v))
        }
    }
    pub fn points(&self, k: &str) -> &[[f64; 2]] {
        match self.get(k).map(|v| &v.value) {
            Some(Value::Points(p)) => p,
            _ => &[],
        }
    }
    pub fn get_bed_excluded_regions_by_extruder(&self) -> Vec<Vec<BedExcludeRegion>> {
        let h = self.float("printable_height").unwrap_or(0.).max(0.);
        let mut master = vec![];
        if let Some(mut p) = polygon(self.points("bed_exclude_area"), true) {
            if self.bool("belt_printer") == Some(true)
                && let Some(angle) = self.float("belt_slice_rotation_angle")
                && let Some(axis) = self.enumeration::<BeltRotationAxis>("belt_slice_rotation")
            {
                for pt in &mut p {
                    for (v, a) in pt.iter_mut().zip([BeltRotationAxis::Y, BeltRotationAxis::X]) {
                        if axis == a {
                            *v = scale(*v as f64 * 1e-6 * (std::f64::consts::PI * angle / 180.).cos())
                        }
                    }
                }
            }
            master.push(BedExcludeRegion { polygon: p, z_min: 0., z_max: h, collision: false, has_z_range: false })
        }
        let mode = self.active_bed_exclude_volume_mode();
        if self.has_bed_exclude_volumes() && mode != Mode::PerExtruder {
            master.extend(specs(self.string(SHARED).unwrap_or_default()).filter_map(|s| region(s, h)))
        }
        let per = self.strings(PER).unwrap_or_default();
        let offsets = self.points("extruder_offset");
        let n = self.floats("nozzle_diameter").unwrap_or_default().len().max(1).max(per.len()).max(offsets.len());
        (0..n)
            .map(|i| {
                let mut out = master.clone();
                if mode == Mode::PerExtruder
                    && let Some(s) = per.get(i)
                {
                    out.extend(specs(s).filter_map(|p| region(p, h)))
                }
                if mode == Mode::ToolheadOffset
                    && let Some(o) = offsets.get(i)
                {
                    let id = self.int("master_extruder_id").unwrap_or(1).max(1) as usize - 1;
                    let r = offsets[id.min(offsets.len() - 1)];
                    for p in out.iter_mut().filter(|r| r.collision).flat_map(|r| &mut r.polygon) {
                        for j in 0..2 {
                            p[j] = p[j].wrapping_add(scale(o[j] - r[j]))
                        }
                    }
                }
                out
            })
            .collect()
    }
    pub fn get_bed_excluded_regions(&self) -> Vec<BedExcludeRegion> {
        let mut groups = self.get_bed_excluded_regions_by_extruder();
        if self.active_bed_exclude_volume_mode() == Mode::Shared {
            groups.truncate(1)
        }
        groups.into_iter().enumerate().flat_map(|(i, v)| v.into_iter().filter(move |r| i == 0 || r.collision)).collect()
    }
    pub fn get_bed_excluded_area(&self) -> Vec<Vec<[i32; 2]>> {
        self.get_bed_excluded_regions()
            .into_iter()
            .filter(|r| (!r.has_z_range || r.z_min <= 1e-4) && r.z_max > 1e-4)
            .map(|r| r.polygon)
            .collect()
    }
}

fn to_points(points: &[[f64; 2]]) -> Vec<Point> {
    points.iter().map(|&[x, y]| Point::new_scale(Scale::Standard, x, y)).collect()
}

pub fn get_shared_poly(areas: &[Vec<[f64; 2]>], bed: &[[f64; 2]]) -> Polygon {
    let mut limited = areas.iter().filter(|a| a.len() >= 3).map(|a| Polygon::new(to_points(a)));
    let Some(mut shared) = limited.next() else {
        return Polygon::new(to_points(&make_counter_clockwise(bed, Scale::Standard)));
    };
    for area in limited {
        let Some(first) = intersection(&area, &shared).into_iter().next() else {
            return Polygon::default();
        };
        shared = first;
    }
    shared
}

pub fn placement_bed_shape(areas: &[Vec<[f64; 2]>], bed: &[[f64; 2]]) -> Vec<Point> {
    let shared = get_shared_poly(areas, bed).points;
    if shared.is_empty() { to_points(&make_counter_clockwise(bed, Scale::Standard)) } else { shared }
}

impl PrintConfig {
    pub fn get_bed_shape(&self, use_share: bool) -> Vec<Point> {
        if use_share {
            placement_bed_shape(&self.extruder_printable_area, &self.printable_area)
        } else {
            to_points(&make_counter_clockwise(&self.printable_area, Scale::Standard))
        }
    }

    pub fn get_bed_shape_with_excluded_area(&self, use_share: bool) -> Polygon {
        let bed = Polygon::new(self.get_bed_shape(use_share));
        let excluded: Vec<_> = DynamicConfig::from_static(self)
            .get_bed_excluded_area()
            .into_iter()
            .map(|ring| Polygon::new(ring.into_iter().map(|[x, y]| Point::new(x.into(), y.into())).collect()))
            .collect();
        diff(&bed, &excluded).into_iter().next().unwrap_or(bed)
    }
}

impl DynamicConfig {
    pub fn get_bed_shape_with_share(&self, use_share: bool) -> Vec<Point> {
        if use_share
            && self.has("printable_area")
            && let Some(Value::PointsGroups(areas)) = self.get("extruder_printable_area").map(|v| &v.value)
        {
            return placement_bed_shape(areas, self.points("printable_area"));
        }
        self.get_bed_shape().into_iter().map(|[x, y]| Point::new(x.into(), y.into())).collect()
    }
}
