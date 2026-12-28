//! libslic3r/BuildVolume.cpp
use orca_geometry::{
    BoundingBoxf3 as Box3, EPSILON, Point, Polygon, Scale, Transformation, Vec3f, circle_ransac, convex_hull,
};
use orca_mesh::IndexedTriangleSet as Mesh;
pub const SCENE_EPSILON: f64 = EPSILON;
pub const BED_EPSILON: f64 = 3. * EPSILON;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildVolumeType {
    Invalid = -1,
    Rectangle,
    Circle,
    Convex,
    Custom,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectState {
    Inside,
    Colliding,
    Outside,
    Below,
    Limited,
}
use ObjectState::*;
#[derive(Clone, Copy, Debug)]
pub enum BedOpenEdge {
    MinX,
    MaxX,
    MinY,
    MaxY,
}
#[derive(Clone, Debug)]
pub struct BuildVolume {
    pub shape: Vec<[f64; 2]>,
    pub bbox: Box3,
    pub kind: BuildVolumeType,
    pub polygon: Polygon,
    pub hull: Polygon,
    pub extruders: Vec<BuildVolume>,
    pub shared: Box3,
    pub circle: Option<orca_geometry::CircleF>,
    scale: Scale,
    edge: Option<BedOpenEdge>,
    same: bool,
}
pub struct PathMove {
    pub position: Vec3f,
    pub extrude: bool,
    pub custom: bool,
    pub width: f32,
    pub height: f32,
}

pub(crate) fn polygon(shape: &[[f64; 2]], s: Scale) -> Polygon {
    Polygon { points: shape.iter().map(|&[x, y]| Point::new_scale(s, x, y)).collect() }
}
pub(crate) fn contains(a: Box3, b: Box3) -> bool {
    a.contains(b.min) && a.contains(b.max)
}
impl BuildVolume {
    pub fn new(shape: &[[f64; 2]], height: f64, areas: &[Vec<[f64; 2]>], heights: &[f64], scale: Scale) -> Self {
        use BuildVolumeType::*;
        let polygon = polygon(shape, scale);
        let hull = convex_hull(polygon.points.clone());
        let mut bbox = Box3::default();
        for &[x, y] in shape {
            bbox.merge([x, y, 0.]);
        }
        bbox.max[2] = height;
        let mut circle = None;
        let bounds = orca_geometry::BoundingBox::from_points(&polygon.points, false);
        let size = bounds.size();
        let eps2 = scale.scaled_epsilon().powi(2);
        let mut kind = Invalid;
        if shape.len() >= 4 && (polygon.area() - size.x as f64 * size.y as f64).abs() < eps2 {
            kind = Rectangle;
            circle = Some(orca_geometry::CircleF {
                center: [(bounds.min.x + bounds.max.x) as f64 * 0.5, (bounds.min.y + bounds.max.y) as f64 * 0.5],
                radius: 0.5 * ((size.x as f64).powi(2) + (size.y as f64).powi(2)).sqrt(),
            });
        } else if shape.len() > 3
            && let Some((c, _)) = circle_ransac(shape, 20)
        {
            let dist = |x: f64, y: f64| ((x - c.center[0]).powi(2) + (y - c.center[1]).powi(2)).sqrt();
            if shape.iter().zip(shape.iter().cycle().skip(1)).all(|(&[x, y], &[u, v])| {
                (dist(x, y) - c.radius).abs() <= 0.005 && c.radius - dist((x + u) * 0.5, (y + v) * 0.5) <= 3.
            }) {
                kind = Circle;
                circle = Some(orca_geometry::CircleF {
                    center: c.center.map(|x| scale.scale(x)),
                    radius: scale.scale(c.radius),
                });
            }
        }
        if kind == Invalid && shape.len() >= 3 {
            circle = crate::circle::enclosing(&hull.points, scale.scaled_epsilon());
            kind = if hull.area() - polygon.area() < eps2 { Convex } else { Custom }
        }
        let mut shared = bbox;
        let mut extruders = Vec::new();
        for (i, a) in areas.iter().enumerate() {
            if a.is_empty() {
                break;
            }
            let h = heights.get(i).copied().unwrap_or(height);
            let mut e = Self::new(a, h, &[], &[], scale);
            e.same = a == shape && h == height;
            if !e.same {
                e.bbox.min[2] = f64::MIN;
            }
            for j in 0..3 {
                shared.min[j] = shared.min[j].max(e.bbox.min[j]);
                shared.max[j] = shared.max[j].min(e.bbox.max[j]);
            }
            extruders.push(e);
        }
        Self {
            shape: shape.to_vec(),
            bbox,
            kind,
            polygon,
            hull,
            circle,
            scale,
            edge: None,
            extruders,
            shared,
            same: false,
        }
    }
    pub fn bounding_mesh(&self, scaled: bool) -> Mesh {
        let [x, y, z] = self.bbox.max.map(|v| if scaled { self.scale.scale(v) } else { v });
        orca_mesh::its_make_cube(x, y, z)
    }
    pub fn bed_center(&self) -> [f64; 2] {
        let [x, y, _] = self.bbox.center();
        [x, y]
    }
    pub fn set_open_edge(&mut self, edge: Option<BedOpenEdge>) {
        self.edge = edge
    }
    fn bounds(&self, ignore: bool, paths: bool) -> Box3 {
        let mut b = self.bbox;
        b.offset(if paths { BED_EPSILON } else { EPSILON });
        if self.bbox.max[2] == 0. {
            b.max[2] = f64::MAX
        }
        if ignore {
            b.min[2] = f64::MIN
        }
        if !paths && let Some(edge) = self.edge {
            match edge {
                BedOpenEdge::MinX => b.min[0] = f64::MIN,
                BedOpenEdge::MaxX => b.max[0] = f64::MAX,
                BedOpenEdge::MinY => b.min[1] = f64::MIN,
                BedOpenEdge::MaxY => b.max[1] = f64::MAX,
            }
        }
        b
    }
    pub fn volume_state_bbox(&self, b: Box3, ignore_bottom: bool) -> ObjectState {
        let a = self.bounds(ignore_bottom, false);
        if a.max[2] <= -EPSILON {
            Below
        } else if contains(a, b) {
            Inside
        } else if a.intersects(b) {
            Colliding
        } else {
            Outside
        }
    }
    fn inside(&self, p: Vec3f, b: Box3, paths: bool) -> bool {
        match self.kind {
            BuildVolumeType::Invalid => return true,
            BuildVolumeType::Rectangle => return (0..3).all(|i| p[i] >= b.min[i] as f32 && p[i] <= b.max[i] as f32),
            _ => {}
        }
        if (paths && p[2] as f64 > b.max[2]) || (!paths && p[2] as f64 >= b.max[2]) {
            return false;
        }
        if self.kind == BuildVolumeType::Circle
            && let Some(c) = self.circle
        {
            let [x, y] = c.center.map(|v| (v * self.scale.factor()) as f32);
            let radius = c.radius;
            // The scene test adds epsilon before unscaling; paths add it afterwards.
            let r = if paths {
                radius * self.scale.factor() + BED_EPSILON
            } else {
                (radius + EPSILON) * self.scale.factor()
            } as f32;
            return (p[0] - x).powi(2) + (p[1] - y).powi(2) <= r * r;
        }
        let pts = &self.hull.points;
        let f = |x| self.scale.unscaled(x);
        pts.iter()
            .zip(pts.iter().cycle().skip(1))
            .all(|(a, b)| (f(b.x) - f(a.x)) * (p[1] as f64 - f(a.y)) >= (f(b.y) - f(a.y)) * (p[0] as f64 - f(a.x)))
    }
    pub fn all_paths_inside(&self, moves: &[PathMove], bbox: Box3, ignore_bottom: bool) -> bool {
        let b = self.bounds(ignore_bottom, true);
        if self.kind == BuildVolumeType::Rectangle && (moves.is_empty() || bbox.defined && contains(b, bbox)) {
            return contains(b, bbox);
        }
        moves
            .iter()
            .filter(|m| m.extrude && !m.custom && m.width != 0. && m.height != 0.)
            .all(|m| self.inside(m.position, b, true))
    }
    pub fn object_state(
        &self,
        mesh: &Mesh,
        t: Transformation,
        may_be_below_bed: bool,
        ignore_bottom: bool,
    ) -> ObjectState {
        if self.kind == BuildVolumeType::Invalid {
            return Inside;
        }
        let b = self.bounds(ignore_bottom, false);
        let z = -EPSILON as f32;
        let mut flags = 0;
        let flag = |p| if self.inside(p, b, false) { 1 } else { 2 };
        let mut below = false;
        for &v in mesh.vertices() {
            let p = t.transform_point_f32(v);
            if may_be_below_bed && p[2] < z {
                below = true;
                continue;
            }
            flags |= flag(p);
            if flags == 3 {
                return Colliding;
            }
        }
        if may_be_below_bed && flags == 0 {
            return Below;
        }
        if below {
            for &[i, j, k] in mesh.indices() {
                for (u, v) in [(k, i), (i, j), (j, k)] {
                    let a = t.transform_point_f32(mesh.vertices()[u]);
                    let b = t.transform_point_f32(mesh.vertices()[v]);
                    if (a[2] < z && b[2] > z) || (b[2] < z && a[2] > z) {
                        let t = (z - a[2]) / (b[2] - a[2]);
                        flags |= flag([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, z]);
                        if flags == 3 {
                            return Colliding;
                        }
                    }
                }
            }
        }
        if flags == 1 { Inside } else { Outside }
    }
    fn check(&self, mask: &mut Vec<bool>, test: impl Fn(&Self) -> bool) -> ObjectState {
        mask.resize(self.extruders.len(), true);
        let mut result = Inside;
        for (e, m) in self.extruders.iter().zip(mask) {
            if !test(e) {
                *m = false;
                result = Limited
            }
        }
        result
    }
    fn allows_bbox(&self, b: Box3) -> bool {
        let mut a = self.bbox;
        a.offset(EPSILON);
        self.same || contains(a, b)
    }
    fn allows_mesh(&self, e: &Self, mesh: &Mesh, t: Transformation) -> bool {
        if e.same || !matches!(e.kind, BuildVolumeType::Circle | BuildVolumeType::Rectangle) {
            return true;
        }
        let mut b = e.bbox;
        b.offset(EPSILON);
        if self.bbox.max[2] == 0. || e.kind == BuildVolumeType::Circle {
            b.max[2] = self.bounds(false, false).max[2]
        }
        !mesh.vertices().is_empty() && mesh.vertices().iter().all(|&v| e.inside(t.transform_point_f32(v), b, false))
    }
    pub fn check_volume_bbox_state_with_extruder_area(&self, b: Box3, index: usize) -> Option<ObjectState> {
        Some(if self.extruders.get(index)?.allows_bbox(b) { Inside } else { Limited })
    }
    pub fn check_object_state_with_extruder_area(
        &self,
        mesh: &Mesh,
        t: Transformation,
        index: usize,
    ) -> Option<ObjectState> {
        Some(if self.allows_mesh(self.extruders.get(index)?, mesh, t) { Inside } else { Limited })
    }
    pub fn check_volume_bbox_state_with_extruder_areas(&self, b: Box3, mask: &mut Vec<bool>) -> ObjectState {
        self.check(mask, |e| e.allows_bbox(b))
    }
    pub fn check_object_state_with_extruder_areas(
        &self,
        mesh: &Mesh,
        t: Transformation,
        mask: &mut Vec<bool>,
    ) -> ObjectState {
        self.check(mask, |e| self.allows_mesh(e, mesh, t))
    }
}
