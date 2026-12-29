//! A whole prime tower, from the priming lines to the last purge: the calls that `Print::_make_wipe_tower` makes on
//! `WipeTower` and `WipeTower2`.
use super::*;

/// A change from one filament to another while the tower prints. Volumes are in mm³.
#[derive(Clone, Copy, Debug)]
pub struct PlannedChange {
    pub old: usize,
    pub new: usize,
    /// Primed on the tower when the change also changes the extruder, or on every change of a Type2 tower.
    pub wipe: f32,
    /// Primed on the tower when only the nozzle of an extruder changes. Type1 alone uses it.
    pub wipe_nozzle_change: f32,
    /// Purged into the tower. Type1 alone uses it.
    pub purge: f32,
}

/// A layer that has a part of the tower. Several layers of the print can share its height.
#[derive(Clone, Debug)]
pub struct PlannedLayer {
    pub z: f32,
    pub height: f32,
    /// The filament that arrives from the layer below.
    pub arriving: usize,
    pub changes: Vec<PlannedChange>,
}

pub struct TowerRequest<'a> {
    pub config: &'a DynamicConfig,
    /// The settings on each layer if filaments move to other nozzles during the print, otherwise nothing.
    pub layer_configs: &'a [&'a DynamicConfig],
    pub scale: Scale,
    pub plate: usize,
    pub origin: [f64; 3],
    /// What the tool ordering says is printed first.
    pub first: usize,
    /// All filaments in the order in which the ordering has them, and so the order of priming.
    pub filaments: &'a [usize],
    /// The filaments of the layers with a tower, in ascending order. Type1 alone uses it.
    pub used: &'a [usize],
    /// The height of the first layer of the skirt, at which priming takes place.
    pub prime_height: f32,
    pub layers: &'a [PlannedLayer],
    /// The top of the last layer of the ordering, and whether that layer still needs the tower.
    pub top: f64,
    pub reaches_top: bool,
    /// The layer height of the first object.
    pub layer_height: f64,
    pub has_tpu: bool,
    /// The area that every extruder reaches.
    pub shared_bed: &'a [Polygon],
}

#[derive(Debug, Default)]
pub struct TowerData {
    pub priming: Vec<ToolChangeResult>,
    pub layers: Vec<Vec<ToolChangeResult>>,
    pub final_purge: Option<ToolChangeResult>,
    /// The length of each filament, with the last purge but without priming.
    pub used: Vec<f32>,
    pub changes: usize,
    pub width: f32,
    pub depth: f32,
    pub height: f32,
    pub brim: f32,
    pub rib_offset: [f32; 2],
    pub rib_width: f32,
    pub rib_length: f32,
    /// The first layer with its brim, before the tower gets its place: minimum and maximum.
    pub bounds: [[f64; 2]; 2],
    /// `WipeTowerMeshData::bottom`.
    pub footprint: Polygon,
    /// Triangles of `WipeTowerMeshData::{real_wipe_tower_mesh, real_brim_mesh}`.
    pub shape: Vec<[[f32; 3]; 3]>,
    pub depths: Vec<(f32, f32)>,
    /// The paths of the outer wall by height. Type1 alone has them.
    pub walls: Vec<(f32, Vec<Vec<Point>>)>,
}

/// Generates the tower that the settings ask for.
pub fn build(request: &TowerRequest<'_>) -> Result<TowerData, &'static str> {
    let mut data = match resolve_type(request.config) {
        WipeTowerType::Type2 => type_two(request)?,
        _ => type_one(request)?,
    };
    data.footprint = bottom(request, &data);
    data.shape = shape(request, &data);
    Ok(data)
}
/// `WipeTower::rib_section`
fn rib_section(r: &TowerRequest<'_>, t: &TowerData, length: f32) -> Polygon {
    let (w, d, s) = (t.width, t.depth, r.scale);
    let p = |x, y| Point::new(s.scaled_f32(x), s.scaled_f32(y));
    let (sin, cos) = (w / d).atan().sin_cos();
    let a = t.rib_width / 2.;
    let diag = (w * w + d * d).sqrt();
    let l = (length - diag) / 2.;
    let (x, y) = (w / diag, d / diag);
    let mut pts = vec![];
    for (u, v, i, j) in [(0., 0., -1., -1.), (w, 0., 1., -1.), (w, d, 1., 1.), (0., d, -1., 1.)] {
        let a1 = p(u, v - j * (a / sin));
        let a2 = p(u - i * (a / cos), v);
        let q = |k: f32| p(u + i * x * l - k * j * y * a, v + j * y * l + k * i * x * a);
        let (start, end) = if i == j { (a1, a2) } else { (a2, a1) };
        pts.extend([start, q(-1.), q(1.), end]);
    }
    pts.dedup();
    let poly = Polygon::new(pts);
    if flag(r.config, "wipe_tower_fillet_wall") { rounded_section(poly, s) } else { poly }
}
fn has_cone(r: &TowerRequest<'_>) -> bool {
    choice(r.config, "wipe_tower_wall_type", WipeTowerWallType::Rectangle) == WipeTowerWallType::Cone
        && resolve_type(r.config) == WipeTowerType::Type2
        && number(r.config, "wipe_tower_cone_angle") > EPSILON
}
fn has_ribs(r: &TowerRequest<'_>, t: &TowerData) -> bool {
    let wall = choice(r.config, "wipe_tower_wall_type", WipeTowerWallType::Rectangle);
    wall == WipeTowerWallType::Rib && t.rib_length > EPSILON as f32
}
const BRIM_HEIGHT: f32 = 0.08;
/// `WipeTowerData::construct_mesh`: the tower as a box or with ribs that shrink to the top, and its brim.
fn shape(r: &TowerRequest<'_>, t: &TowerData) -> Vec<[[f32; 3]; 3]> {
    let s = r.scale;
    let mut out = vec![];
    // Walls between two outlines with the same number of points, and both ends.
    let mut join = |low: &Polygon, high: &Polygon, top: f32, by: [f32; 2]| {
        let tiny = s.scaled(EPSILON) as f64;
        if low.points.len() != high.points.len() || low.area() < tiny || high.area() < tiny {
            return;
        }
        let at = |p: Point, z: f32| [s.unscaled_f32(p.x) + by[0], s.unscaled_f32(p.y) + by[1], z];
        let ends =
            |p: &Polygon| orca_geometry::triangulation::triangulate(&ExPolygon { contour: p.clone(), holes: vec![] });
        out.extend(ends(low).iter().map(|t| [t[1], t[0], t[2]].map(|i| at(low.points[i], 0.))));
        out.extend(ends(high).iter().map(|t| t.map(|i| at(high.points[i], top))));
        let n = low.points.len();
        for i in 0..n {
            let j = (i + 1) % n;
            let (a, b) = (at(low.points[i], 0.), at(low.points[j], 0.));
            let (c, d) = (at(high.points[i], top), at(high.points[j], top));
            out.extend([[a, b, c], [d, c, b]]);
        }
    };
    if t.footprint.points.is_empty() {
        return out;
    }
    let (w, d, b) = (t.width, t.depth, t.brim);
    let cube = |x: f32, y: f32, z: f32, by: f32| {
        let mut m = orca_mesh::its_make_cube(x.into(), y.into(), z.into());
        m.translate([by, by, 0.]);
        m.indices().iter().map(|f| f.map(|i| m.vertices()[i])).collect::<Vec<_>>()
    };
    let brim = brimmed(r, t);
    if has_ribs(r, t) {
        let (low, high) = (rib_section(r, t, t.rib_length), rib_section(r, t, (w * w + d * d).sqrt()));
        join(&low, &high, t.height, t.rib_offset);
        join(&brim, &brim, BRIM_HEIGHT, t.rib_offset);
    } else {
        let has_cone = has_cone(r);
        if has_cone {
            join(&brim, &brim, BRIM_HEIGHT, [0.; 2]);
        } else {
            out = cube(w + 2. * b, d + 2. * b, BRIM_HEIGHT, -b);
        }
        out.splice(..0, cube(w, d, t.height, 0.));
    }
    out
}
fn bottom(r: &TowerRequest<'_>, t: &TowerData) -> Polygon {
    let mut poly = brimmed(r, t);
    if has_ribs(r, t) {
        poly.translate(Point::new(r.scale.scaled_f32(t.rib_offset[0]), r.scale.scaled_f32(t.rib_offset[1])));
    }
    poly
}
/// The first layer with its brim, without the offset of the ribs.
fn brimmed(r: &TowerRequest<'_>, t: &TowerData) -> Polygon {
    let (w, d, h, b) = (t.width, t.depth, t.height, t.brim);
    let s = r.scale;
    let p = |x, y| Point::new(s.scaled_f32(x), s.scaled_f32(y));
    if w.min(d).min(h) < EPSILON as f32 {
        return Polygon::default();
    }
    let mut poly = if has_ribs(r, t) {
        rib_section(r, t, t.rib_length)
    } else if has_cone(r) {
        outline(
            r.config,
            WipeTowerType::Type2,
            Footprint { width: w as f64, depth: d as f64, height: h as f64, brim_width: b as f64 },
            s,
        )
    } else {
        return Polygon::new(vec![p(-b, -b), p(w + b, -b), p(w + b, d + b), p(-b, d + b)]);
    };
    if let Some(q) = offset_polygon(&poly, s.scaled_f32(b) as f32, Join::MITER).into_iter().next() {
        poly = q;
    }
    poly
}
