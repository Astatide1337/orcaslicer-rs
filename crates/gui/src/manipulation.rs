//! Moving, turning and sizing what is selected, as Selection.cpp and `GLCanvas3D::do_move` and its siblings do it.
pub(crate) mod grabber;
pub mod tools;
use crate::scene::{Editor, Scene, Tool};
use glam::DVec3;
use orca_edit::{Alignment, alignment_offsets};
use orca_geometry::{BoundingBoxf3, Matrix3d, Transformation, Vec3d, assemble_transform};
use orca_mesh::IndexedTriangleSet;
use orca_model::{ModelObject, ModelVolume};
use std::sync::{Arc, Mutex, Weak};

const SINKING: f64 = -0.001f32 as f64;
/// The largest size of a part, in mm.
pub const LARGEST: f64 = 9999.99;

/// `ECoordinatesType`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Space {
    #[default]
    World,
    Object,
    Part,
}

/// The selection: copies of objects, or one part.
#[derive(Clone, Debug, PartialEq)]
pub enum Picked {
    Copies(Vec<(usize, usize)>),
    Parts { object: usize, parts: Vec<usize> },
}

/// Where everything selected was before it moved: the cache of the original's `Selection`.
#[derive(Clone)]
pub struct Places {
    picked: Picked,
    objects: Vec<(usize, Vec<Transformation>, Vec<Transformation>)>,
    /// The lowest point of each copy.
    low: Vec<Vec<f64>>,
    center: DVec3,
    pivot: DVec3,
}

/// A box around the selection along the axes in use.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub axes: [DVec3; 3],
    pub half: DVec3,
    pub center: DVec3,
}
impl Frame {
    /// A point given from the center along the axes.
    pub fn at(&self, p: DVec3) -> DVec3 {
        self.center + self.axes[0] * p.x + self.axes[1] * p.y + self.axes[2] * p.z
    }
}

/// What the panel of the tools shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Values {
    pub title: &'static str,
    pub position: Vec3d,
    /// In degrees.
    pub angles: Vec3d,
    /// In percent.
    pub scale: Vec3d,
    pub size: Vec3d,
    unscaled: Vec3d,
}
impl Values {
    /// `limit_scaling_ratio`
    pub fn limit(&self, factors: Vec3d) -> Vec3d {
        std::array::from_fn(|i| {
            if factors[i] * self.unscaled[i] > LARGEST { LARGEST / self.unscaled[i] } else { factors[i] }
        })
    }
}

fn shift(v: DVec3) -> Transformation {
    let mut t = Transformation::default();
    t.set_offset(v.into());
    t
}
fn about(p: DVec3, t: Transformation) -> Transformation {
    shift(p).compose(t).compose(shift(-p))
}
fn grown(v: Vec3d) -> Transformation {
    Transformation::from_linear([[v[0], 0., 0.], [0., v[1], 0.], [0., 0., v[2]]])
}
fn turned(angles: Vec3d) -> Transformation {
    assemble_transform([0.; 3], angles, [1.; 3], [1.; 3])
}
fn point(t: Transformation, p: DVec3) -> DVec3 {
    t.transform_point(p.into()).into()
}
fn rotation(t: Transformation) -> Transformation {
    t.decompose().map_or(Transformation::default(), |d| Transformation::from_linear(d.rotation))
}
fn scaling(t: Transformation) -> Transformation {
    let Some(mut d) = t.decompose() else { return Transformation::default() };
    for i in 0..3 {
        d.scale[i][i] = d.scale[i][i].abs();
    }
    Transformation::from_linear(d.scale)
}
fn left_handed(t: Transformation) -> bool {
    let [a, b, c] = t.linear().map(DVec3::from);
    a.dot(b.cross(c)) < 0.
}
/// The turn of a body. A mirrored one takes turns about its Y and Z axes the other way around.
fn rigid(t: Transformation, angles: Vec3d) -> (Transformation, Transformation) {
    let turn = turned(angles);
    if !left_handed(t) {
        return (rotation(t), turn);
    }
    let about_x = DVec3::from(angles).normalize_or_zero().abs().abs_diff_eq(DVec3::X, 1e-12);
    (t.without_offset().without_scaling_factor(), if about_x { turn } else { turn.inverse() })
}
fn columns(m: Matrix3d) -> [DVec3; 3] {
    std::array::from_fn(|j| DVec3::new(m[0][j], m[1][j], m[2][j]))
}

/// `Transformation::get_rotation_by_quaternion`. The original reads the quaternion off the matrix with its scaling, so
/// parts that are turned and sized show other angles than they were turned by.
pub fn quaternion_angles(t: Transformation) -> Vec3d {
    let m = t.linear();
    let trace = m[0][0] + m[1][1] + m[2][2];
    let mut q = [0.; 4];
    if trace > 0. {
        let root = (trace + 1.).sqrt();
        q[3] = 0.5 * root;
        let s = 0.5 / root;
        q[0] = (m[2][1] - m[1][2]) * s;
        q[1] = (m[0][2] - m[2][0]) * s;
        q[2] = (m[1][0] - m[0][1]) * s;
    } else {
        let mut i = usize::from(m[1][1] > m[0][0]);
        if m[2][2] > m[i][i] {
            i = 2;
        }
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let root = (m[i][i] - m[j][j] - m[k][k] + 1.).sqrt();
        q[i] = 0.5 * root;
        let s = 0.5 / root;
        q[3] = (m[k][j] - m[j][k]) * s;
        q[j] = (m[j][i] + m[i][j]) * s;
        q[k] = (m[k][i] + m[i][k]) * s;
    }
    let length = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    let [x, y, z, w] = q.map(|v| v / length);
    Transformation::from_linear([
        [1. - 2. * (y * y + z * z), 2. * (x * y - z * w), 2. * (x * z + y * w)],
        [2. * (x * y + z * w), 1. - 2. * (x * x + z * z), 2. * (y * z - x * w)],
        [2. * (x * z - y * w), 2. * (y * z + x * w), 1. - 2. * (x * x + y * y)],
    ])
    .rotation_angles()
}

/// The points of the convex hull, or of the mesh when it has none.
fn hull(v: &ModelVolume) -> Arc<Vec<Vec3d>> {
    type Known = Vec<(Weak<IndexedTriangleSet>, Arc<Vec<Vec3d>>)>;
    static KNOWN: Mutex<Known> = Mutex::new(vec![]);
    let Ok(mut known) = KNOWN.lock() else { return Default::default() };
    let mesh = Arc::downgrade(&v.mesh);
    if let Some((_, points)) = known.iter().find(|k| k.0.ptr_eq(&mesh)) {
        return points.clone();
    }
    known.retain(|k| k.0.strong_count() > 0);
    let points = match v.convex_hull() {
        Ok(h) => h.vertices().iter().map(|p| p.map(f64::from)).collect(),
        Err(_) => v.mesh.vertices().iter().map(|p| p.map(f64::from)).collect::<Vec<_>>(),
    };
    let points = Arc::new(points);
    known.push((mesh, points.clone()));
    points
}

/// The bounds along `axes` of bodies with their places.
fn extent(bodies: &[(Transformation, Arc<Vec<Vec3d>>)], axes: [DVec3; 3]) -> BoundingBoxf3 {
    let mut out = BoundingBoxf3::default();
    for (t, points) in bodies {
        for &p in points.iter() {
            let p = point(*t, p.into());
            out.merge(axes.map(|a| a.dot(p)));
        }
    }
    out
}

/// The sphere through one to four points.
fn through(points: &[DVec3]) -> (DVec3, f64) {
    let Some((&first, rest)) = points.split_first() else { return (DVec3::ZERO, -1.) };
    let edges: Vec<_> = rest.iter().map(|&p| p - first).collect();
    let n = edges.len();
    let mut m: Vec<Vec<f64>> =
        edges.iter().map(|a| edges.iter().map(|b| 2. * a.dot(*b)).chain([a.length_squared()]).collect()).collect();
    for i in 0..n {
        let Some(best) = (i..n).max_by(|&a, &b| m[a][i].abs().total_cmp(&m[b][i].abs())) else { continue };
        m.swap(i, best);
        if m[i][i].abs() < 1e-12 {
            continue;
        }
        for r in 0..n {
            if r != i {
                let f = m[r][i] / m[i][i];
                let from = m[i].clone();
                m[r].iter_mut().zip(from).for_each(|(v, by)| *v -= f * by);
            }
        }
    }
    let out = edges.iter().enumerate().filter(|(i, _)| m[*i][*i].abs() >= 1e-12);
    let out: DVec3 = out.map(|(i, e)| *e * (m[i][n] / m[i][i])).sum();
    (first + out, out.length())
}
/// The smallest sphere around some points, with `held` on its surface.
fn smallest(points: &[DVec3], held: &mut Vec<DVec3>) -> (DVec3, f64) {
    let mut out = through(held);
    if held.len() == 4 {
        return out;
    }
    for (i, &p) in points.iter().enumerate() {
        if p.distance(out.0) > out.1 + 1e-9 * (1. + out.1) {
            held.push(p);
            out = smallest(&points[..i], held);
            held.pop();
        }
    }
    out
}

impl Scene {
    pub fn picked(&self) -> Option<Picked> {
        let mut copies = vec![];
        for &i in &self.selected {
            let o = self.model.objects.get(i)?;
            let parts: Vec<_> = (0..o.volumes.len()).filter(|&v| self.picks(o.volumes[v].id)).collect();
            if !parts.is_empty() {
                return (!o.instances.is_empty()).then_some(Picked::Parts { object: i, parts });
            }
            let some = o.instances.iter().any(|v| self.picks(v.id));
            copies.extend((0..o.instances.len()).filter(|&k| !some || self.picks(o.instances[k].id)).map(|k| (i, k)));
        }
        (!copies.is_empty()).then_some(Picked::Copies(copies))
    }
    /// The selected bodies with their places in the world.
    fn bodies(&self, picked: &Picked) -> Vec<(Transformation, Arc<Vec<Vec3d>>)> {
        match picked {
            Picked::Copies(all) => {
                let bodies = all.iter().flat_map(|&(i, k)| {
                    let o = &self.model.objects[i];
                    let t = o.instances[k].transform;
                    o.volumes.iter().map(move |v| (t.compose(v.transform), hull(v)))
                });
                bodies.collect()
            }
            Picked::Parts { object, parts } => {
                let o = &self.model.objects[*object];
                let t = o.instances[0].transform;
                parts.iter().map(|&v| (t.compose(o.volumes[v].transform), hull(&o.volumes[v]))).collect()
            }
        }
    }
    /// The places of the first selected copy and of the first body in it.
    fn first(&self, picked: &Picked) -> (Transformation, Transformation) {
        let (o, copy, part) = match picked {
            Picked::Copies(all) => (all[0].0, all[0].1, 0),
            Picked::Parts { object, parts } => (*object, 0, parts[0]),
        };
        let o = &self.model.objects[o];
        (o.instances[copy].transform, o.volumes.get(part).map_or_else(Default::default, |v| v.transform))
    }
    fn axes(&self, picked: &Picked, space: Space) -> [DVec3; 3] {
        let (copy, part) = self.first(picked);
        let t = match (space, picked) {
            (Space::World, _) | (Space::Part, Picked::Copies(_)) => return DVec3::AXES,
            (Space::Object, _) => copy,
            (Space::Part, _) => copy.compose(part),
        };
        columns(t.without_scaling_factor().linear())
    }
    /// `get_bounding_box_in_reference_system`
    pub fn frame(&self, space: Space) -> Option<Frame> {
        let picked = self.picked()?;
        let bodies = self.bodies(&picked);
        let axes = self.axes(&picked, space);
        let b = extent(&bodies, axes);
        let (mut half, mut middle) = (DVec3::from(b.size()) * 0.5, DVec3::from(b.center()));
        if space == Space::Part && bodies.len() == 1 && matches!(picked, Picked::Parts { .. }) {
            // The handles of a part stand around its origin.
            let zero = DVec3::from(bodies[0].0.offset());
            middle = DVec3::from(axes.map(|a| a.dot(zero)));
            half = (middle - DVec3::from(b.min)).abs().max((middle - DVec3::from(b.max)).abs());
        }
        let center = axes[0] * middle.x + axes[1] * middle.y + axes[2] * middle.z;
        Some(Frame { axes, half, center })
    }
    /// The smallest sphere around the selection.
    pub fn sphere(&self) -> Option<(DVec3, f64)> {
        let bodies = self.bodies(&self.picked()?);
        let mut points: Vec<DVec3> =
            bodies.iter().flat_map(|(t, all)| all.iter().map(|&p| point(*t, p.into()))).collect();
        // A mixed order keeps the search short.
        let mut seed = 1u64;
        for i in (1..points.len()).rev() {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            points.swap(i, (seed >> 33) as usize % (i + 1));
        }
        (!points.is_empty()).then(|| smallest(&points, &mut vec![]))
    }
    /// `GizmoObjectManipulation::update_settings_value`
    pub fn values(&self, space: Space) -> Option<Values> {
        let picked = self.picked()?;
        let size = (self.frame(space)?.half * 2.).to_array();
        let mut out = Values {
            title: "Object operations",
            position: [0.; 3],
            angles: [0.; 3],
            scale: [100.; 3],
            size,
            unscaled: size,
        };
        let angles = |t| quaternion_angles(t).map(|a| if a.to_degrees().abs() < 0.001 { 0. } else { a.to_degrees() });
        let (copy, body) = self.first(&picked);
        match &picked {
            Picked::Copies(all) if all.len() == 1 => {
                if space == Space::World {
                    out.position = copy.offset();
                }
                out.angles = angles(copy);
                // The size of modifiers counts for the size, and for the scale only along the object.
                out.unscaled = self.unscaled(space, space == Space::World);
                out.scale = std::array::from_fn(|i| out.size[i] / out.unscaled[i] * 100.);
            }
            Picked::Copies(_) if self.selected.len() == 1 => {
                out.position = extent(&self.bodies(&picked), DVec3::AXES).center();
            }
            Picked::Copies(_) => out.title = "Group operations",
            Picked::Parts { parts, .. } if parts.len() > 1 => out.title = "Group operations",
            Picked::Parts { .. } => {
                out.title = "Volume operations";
                out.angles = angles(body);
                match space {
                    Space::World => out.position = copy.compose(body).offset(),
                    Space::Object => out.position = body.offset(),
                    Space::Part => out.scale = body.decompose()?.scaling_factor().map(|v| v * 100.),
                }
            }
        }
        Some(out)
    }
    /// The size of the selected copy at its original scale.
    fn unscaled(&self, space: Space, parts_only: bool) -> Vec3d {
        let Some(Picked::Copies(all)) = self.picked() else { return [1.; 3] };
        let (o, k) = (&self.model.objects[all[0].0], all[0].1);
        let t = match space {
            Space::Object => Transformation::default(),
            _ => o.instances[k].transform.without_scaling_factor(),
        };
        let bodies = o.volumes.iter().filter(|v| !parts_only || v.is_model_part());
        let bodies: Vec<_> = bodies.map(|v| (t.compose(v.transform), hull(v))).collect();
        extent(&bodies, DVec3::AXES).size()
    }
    pub fn places(&self) -> Option<Places> {
        let picked = self.picked()?;
        let objects = self.selected.iter().map(|&i| {
            let o = &self.model.objects[i];
            (i, o.instances.iter().map(|v| v.transform).collect(), o.volumes.iter().map(|v| v.transform).collect())
        });
        let low = |o: &ModelObject| o.instances.iter().map(|k| o.instance_bounding_box(k, false).min[2]).collect();
        Some(Places {
            objects: objects.collect(),
            low: self.selected.iter().map(|&i| low(&self.model.objects[i])).collect(),
            center: extent(&self.bodies(&picked), DVec3::AXES).center().into(),
            pivot: self.sphere().map_or(DVec3::ZERO, |s| s.0),
            picked,
        })
    }
    fn restore(&mut self, places: &Places) {
        for (i, copies, parts) in &places.objects {
            let o = &mut self.model.objects[*i];
            o.instances.iter_mut().zip(copies).for_each(|(v, t)| v.transform = *t);
            o.volumes.iter_mut().zip(parts).for_each(|(v, t)| v.transform = *t);
        }
    }
    /// Gives the selected bodies new places, and keeps the other copies of an object turned and sized alike.
    fn put(
        &mut self,
        places: &Places,
        follow: bool,
        copy: impl Fn(Transformation) -> Transformation,
        part: impl Fn(Transformation, Transformation) -> Transformation,
    ) {
        self.restore(places);
        let all = match &places.picked {
            Picked::Parts { object, parts } => {
                let o = &mut self.model.objects[*object];
                for &p in parts {
                    o.volumes[p].transform = part(o.instances[0].transform, o.volumes[p].transform);
                }
                return;
            }
            Picked::Copies(all) => all,
        };
        for (i, old, _) in &places.objects {
            let moved: Vec<_> = all.iter().filter(|k| k.0 == *i).map(|k| k.1).collect();
            let o = &mut self.model.objects[*i];
            for &k in &moved {
                o.instances[k].transform = copy(old[k]);
            }
            let (from, to) = (old[moved[0]], o.instances[moved[0]].transform);
            for (k, other) in o.instances.iter_mut().enumerate().filter(|(k, _)| !moved.contains(k)) {
                let mut offset = old[k].offset();
                offset[2] = to.offset()[2];
                if follow || left_handed(from) != left_handed(to) {
                    let turn = old[k].without_offset().compose(from.without_offset().inverse());
                    other.transform = turn.compose(to.without_offset());
                }
                other.transform.set_offset(offset);
            }
        }
    }
    /// `Selection::translate`
    pub fn translate(&mut self, places: &Places, by: DVec3, space: Space) {
        self.put(
            places,
            false,
            |t| {
                let by = if space == Space::Object { point(rotation(t), by) } else { by };
                shift(by).compose(t)
            },
            |copy, t| match space {
                Space::World => shift(point(copy.without_offset().inverse(), by)).compose(t),
                Space::Object => shift(by).compose(t),
                Space::Part => t.compose(shift(by)),
            },
        );
        // `ensure_not_below_bed`
        const ABOVE: f64 = 0.05f32 as f64;
        for (i, ..) in &places.objects {
            let o = &mut self.model.objects[*i];
            for k in 0..o.instances.len() {
                let short = ABOVE - o.instance_bounding_box(&o.instances[k], false).max[2];
                match &places.picked {
                    _ if short <= 0. => (),
                    Picked::Copies(_) => o.instances[k].translate([0., 0., short]),
                    Picked::Parts { parts, .. } if k == 0 => {
                        for &v in parts {
                            let t = &mut o.volumes[v].transform;
                            let mut offset = t.offset();
                            offset[2] += short;
                            t.set_offset(offset);
                        }
                    }
                    Picked::Parts { .. } => (),
                }
            }
        }
    }
    /// `Selection::rotate`, by angles in radians of which one is not zero.
    pub fn rotate(&mut self, places: &Places, angles: Vec3d, space: Space, independent: bool) {
        let pivot = places.pivot;
        let together = matches!(&places.picked, Picked::Parts { parts, .. } if parts.len() > 1);
        let (space, independent) = if together { (Space::World, false) } else { (space, independent) };
        let apart = independent && matches!(&places.picked, Picked::Copies(all) if all.len() > 1);
        let copy = |t: Transformation| {
            if space != Space::Object {
                return about(if apart { t.offset().into() } else { pivot }, turned(angles)).compose(t);
            }
            let (body, turn) = rigid(t, angles);
            let linear = t.without_offset();
            let turn = linear.inverse().compose(body).compose(turn).compose(body.inverse()).compose(linear);
            t.compose(about(point(t.inverse(), pivot), turn))
        };
        let part = |copy: Transformation, t: Transformation| {
            let linear = copy.without_offset();
            let pivot = if independent { t.offset().into() } else { point(copy.inverse(), pivot) };
            match space {
                Space::World => about(pivot, linear.inverse().compose(turned(angles)).compose(linear)).compose(t),
                Space::Object => {
                    let size = scaling(copy);
                    about(pivot, size.inverse().compose(turned(angles)).compose(size)).compose(t)
                }
                Space::Part => {
                    let (body, turn) = rigid(t, angles);
                    let to = body.inverse().compose(scaling(copy)).compose(t.without_offset());
                    t.compose(to.inverse().compose(turn).compose(to))
                }
            }
        };
        // Copies keep their own turn about the upright axis.
        let upright = |t: Transformation| t.linear()[2];
        let tilts = match &places.picked {
            Picked::Copies(all) => all.iter().any(|&(i, k)| {
                let Some(old) = places.objects.iter().find(|o| o.0 == i).map(|o| o.1[k]) else { return false };
                let [a, b] = [old, copy(old)].map(|t| upright(rotation(t)));
                (0..3).any(|j| (a[j] - b[j]).abs() > 1e-4)
            }),
            Picked::Parts { .. } => false,
        };
        let axis = (0..3).fold(0, |best, i| if angles[i].abs() > angles[best].abs() { i } else { best });
        let follow = if space == Space::Object { tilts } else { axis != 2 } || angles == [0.; 3];
        self.put(places, follow, copy, part);
    }
    /// `Selection::scale_and_translate`, by factors for the present size.
    pub fn resize(&mut self, places: &Places, factors: Vec3d, by: DVec3, space: Space) {
        let center = places.center;
        // Several parts grow about their middle, along the axes of the world.
        let together = matches!(&places.picked, Picked::Parts { parts, .. } if parts.len() > 1);
        let space = if together { Space::World } else { space };
        self.put(
            places,
            true,
            |t| {
                if space != Space::Object {
                    return about(center, shift(by).compose(grown(factors))).compose(t);
                }
                let Some(d) = t.decompose() else { return t };
                let offset = DVec3::from(t.offset());
                let pivot = center - offset;
                shift(pivot + offset + by)
                    .compose(Transformation::from_linear(d.rotation))
                    .compose(Transformation::from_linear(d.scale))
                    .compose(grown(factors))
                    .compose(shift(-point(t.without_offset().inverse(), pivot)))
            },
            |copy, t| {
                let linear = copy.without_offset();
                let pivot = if together { point(copy.inverse(), center) } else { t.offset().into() };
                let local = |t: Transformation| point(t.without_offset().inverse(), point(linear.inverse(), by));
                match space {
                    Space::World => {
                        let grow = shift(by).compose(grown(factors));
                        about(pivot, linear.inverse().compose(grow).compose(linear)).compose(t)
                    }
                    Space::Object => {
                        let by = point(linear.inverse(), by);
                        about(pivot, shift(by).compose(grown(factors))).compose(t)
                    }
                    Space::Part => t.compose(shift(local(t)).compose(grown(factors))),
                }
            },
        );
        // The assembly view shows a copy in its present size.
        let Picked::Copies(all) = &places.picked else { return };
        for &(i, k) in all {
            let copy = &mut self.model.objects[i].instances[k];
            if let (Some(now), Some((pose, _))) = (copy.transform.decompose(), &mut copy.assemble)
                && pose.decompose().is_some()
            {
                pose.set_scaling_factor(now.scaling_factor());
            }
        }
    }
    /// Puts parts back on the bed after a change, except for those that were left below it.
    pub fn land(&mut self, places: &Places, tool: Tool) {
        for ((i, ..), low) in places.objects.iter().zip(&places.low) {
            let o = &mut self.model.objects[*i];
            for k in (0..o.instances.len()).filter(|_| o.auto_drop) {
                let z = o.instance_bounding_box(&o.instances[k], false).min[2];
                if z != 0. && (z > SINKING || tool != Tool::Move && low[k] >= SINKING) {
                    o.instances[k].translate([0., 0., -z]);
                }
            }
        }
    }
    /// How far the selection is above the bed.
    pub fn height(&self) -> f64 {
        match self.picked() {
            None => 0.,
            Some(p @ Picked::Parts { .. }) => extent(&self.bodies(&p), DVec3::AXES).min[2],
            Some(Picked::Copies(all)) => {
                let low = all.iter().map(|&(i, k)| {
                    let o = &self.model.objects[i];
                    o.instance_bounding_box(&o.instances[k], false).min[2]
                });
                low.reduce(f64::min).unwrap_or(0.)
            }
        }
    }
    pub fn can_drop(&self) -> bool {
        self.height().abs() > -SINKING
    }
    /// The place of the part, or else the copy, that the angles belong to.
    pub fn body(&self) -> Option<Transformation> {
        let picked = self.picked()?;
        let (copy, part) = self.first(&picked);
        match &picked {
            Picked::Parts { parts, .. } => (parts.len() == 1).then_some(part),
            Picked::Copies(all) => (all.len() == 1).then_some(copy),
        }
    }
    /// Turns the part or copy back to `to`, or straight without it.
    fn straighten(&mut self, places: &Places, to: Option<Transformation>) {
        match &places.picked {
            Picked::Copies(all) if all.len() > 1 => return,
            Picked::Parts { parts, .. } if parts.len() > 1 => return,
            _ => (),
        }
        let back = |t: Transformation| {
            let mut out = to.unwrap_or(t);
            out.set_offset(t.offset());
            if to.is_none() {
                out.reset_rotation();
            }
            out
        };
        self.put(places, false, back, |_, t| back(t));
        if let Picked::Copies(all) = &places.picked {
            let (i, one) = all[0];
            for (_, v) in self.model.objects[i].instances.iter_mut().enumerate().filter(|(k, _)| *k != one) {
                v.transform.reset_rotation();
            }
        }
    }
}

/// A value typed into the panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edit {
    Position(usize, f64),
    /// Degrees from the turn that the panel shows.
    Turn(usize, f64),
    Angle(usize, f64),
    /// Percent.
    Scale(usize, f64),
    Size(usize, f64),
    ResetTurn(Option<Transformation>),
    ResetScale,
    Drop,
    Align(usize, Alignment),
}

impl Editor {
    pub fn change(&mut self, edit: Edit, space: Space, uniform: bool, to_parent: bool) -> Result<(), String> {
        let (Some(places), Some(now)) = (self.scene.places(), self.scene.values(space)) else { return Ok(()) };
        let near = |shown: f64, v: f64| ((shown * 100.).round() / 100. - v).abs() < 1e-4;
        let only = |axis: usize, v: f64| DVec3::AXES[axis] * v;
        let single = matches!(&places.picked, Picked::Copies(all) if all.len() == 1);
        let part = matches!(places.picked, Picked::Parts { .. });
        let scaled = |axis: usize, all: Vec3d| {
            let all = now.limit(if uniform { [all[axis]; 3] } else { all });
            if !single {
                return all;
            }
            // From the original size to the present one.
            let full = self.scene.unscaled(space, false);
            std::array::from_fn(|i| all[i] * full[i] / now.size[i])
        };
        let (tool, factors) = match edit {
            Edit::Position(i, v) if near(now.position[i], v) => return Ok(()),
            Edit::Turn(_, 0.) => return Ok(()),
            Edit::Angle(i, v) if near(now.angles[i], v) => return Ok(()),
            Edit::Scale(i, v) if v <= 0. || near(now.scale[i], v) => return Ok(()),
            Edit::Size(i, v) if v <= 0. || near(now.size[i], v) => return Ok(()),
            Edit::Scale(i, v) => {
                let mut all = now.scale;
                all[i] = v;
                let base = if single { [100.; 3] } else { now.scale };
                (Tool::Scale, scaled(i, std::array::from_fn(|k| all[k] / base[k])))
            }
            Edit::Size(i, v) => {
                let mut all = now.size;
                all[i] = v;
                let base = if single { self.scene.unscaled(space, false) } else { now.size };
                (Tool::Scale, scaled(i, std::array::from_fn(|k| all[k] / base[k])))
            }
            Edit::ResetScale => {
                let base = now.scale.map(|v| 100. / v);
                (Tool::Scale, if single { scaled(0, [1.; 3]) } else { base })
            }
            Edit::Turn(..) | Edit::Angle(..) | Edit::ResetTurn(_) => (Tool::Rotate, [1.; 3]),
            Edit::Position(..) | Edit::Drop | Edit::Align(..) => (Tool::Move, [1.; 3]),
        };
        self.edit(|s| {
            match edit {
                Edit::Position(i, v) => s.translate(&places, only(i, v - now.position[i]), space),
                Edit::Turn(i, v) => s.rotate(&places, only(i, v.to_radians()).into(), space, single),
                Edit::Angle(i, v) => {
                    s.rotate(&places, only(i, (v - now.angles[i]).to_radians()).into(), space, single);
                }
                Edit::Scale(..) | Edit::Size(..) | Edit::ResetScale => {
                    s.resize(&places, factors, DVec3::ZERO, space);
                }
                Edit::ResetTurn(to) => s.straighten(&places, to),
                Edit::Drop => {
                    let z = if part { extent(&s.bodies(&places.picked), DVec3::AXES).min[2] } else { s.height() };
                    s.translate(&places, only(2, -z), Space::World);
                }
                Edit::Align(axis, how) => s.align(&places, axis, how, space, to_parent)?,
            }
            s.land(&places, tool);
            Ok(())
        })
    }
}

/// GLGizmoAlignment.cpp
impl Scene {
    /// One copy, whose parts are aligned.
    fn one_copy(&self, picked: &Picked, to_parent: bool) -> Option<(usize, usize)> {
        match picked {
            Picked::Parts { object, .. } => Some((*object, 0)),
            Picked::Copies(all) => (all.len() == 1 && !to_parent).then(|| all[0]),
        }
    }
    fn aligned_parts(&self, picked: &Picked) -> Vec<usize> {
        let Some((i, _)) = self.one_copy(picked, false) else { return vec![] };
        let o = &self.model.objects[i];
        if o.cut_id.is_some() {
            return vec![];
        }
        match picked {
            Picked::Parts { parts, .. } => parts.clone(),
            Picked::Copies(_) => (0..o.volumes.len()).filter(|&v| o.volumes[v].is_model_part()).collect(),
        }
    }
    /// How many things would move, or why none can.
    pub fn align_count(&self, axis: usize, to_parent: bool) -> Result<usize, &'static str> {
        let Some(picked) = self.picked() else { return Ok(0) };
        if self.one_copy(&picked, to_parent).is_some() {
            return match self.aligned_parts(&picked).len() {
                0 => Err("Parts of a cut object cannot be moved"),
                n => Ok(n),
            };
        }
        let Picked::Copies(all) = picked else { return Ok(0) };
        if axis == 2 && to_parent {
            return Err("Aligning to the plate is available in X and Y only");
        }
        if axis == 2 && all.iter().any(|k| self.model.objects[k.0].auto_drop) {
            return Err("Turn off Auto-Drop for the selected objects to move them in Z");
        }
        if to_parent {
            let first = self.plates.find_instance(all[0]);
            if first.is_none() || all.iter().any(|&k| self.plates.find_instance(k) != first) {
                return Err("All selected objects must be on the same plate");
            }
        }
        Ok(all.len())
    }
    pub fn can_align(&self, axis: usize, how: Alignment, to_parent: bool) -> bool {
        let least = if how == Alignment::Distribute { 3 } else { 1 + usize::from(!to_parent) };
        self.align_count(axis, to_parent).is_ok_and(|n| n >= least)
    }
    /// The axes that things are aligned along.
    pub fn align_axes(&self, space: Space, to_parent: bool) -> [DVec3; 3] {
        let Some(picked) = self.picked() else { return DVec3::AXES };
        // A plate has the axes of the world.
        if space != Space::Object || to_parent && matches!(picked, Picked::Copies(_)) {
            return DVec3::AXES;
        }
        self.axes(&picked, space)
    }
    fn align_boxes(&self, picked: &Picked, axes: [DVec3; 3], to_parent: bool) -> Vec<BoundingBoxf3> {
        if let Some((i, k)) = self.one_copy(picked, to_parent) {
            let o = &self.model.objects[i];
            let t = o.instances[k].transform;
            let body = |v: usize| extent(&[(t.compose(o.volumes[v].transform), hull(&o.volumes[v]))], axes);
            return self.aligned_parts(picked).into_iter().map(body).collect();
        }
        let Picked::Copies(all) = picked else { return vec![] };
        let boxes = all.iter().map(|&(i, k)| {
            let o = &self.model.objects[i];
            let t = o.instances[k].transform;
            let parts = o.volumes.iter().filter(|v| v.is_model_part());
            extent(&parts.map(|v| (t.compose(v.transform), hull(v))).collect::<Vec<_>>(), axes)
        });
        boxes.collect()
    }
    /// The box that things are aligned to.
    pub fn align_target(&self, space: Space, to_parent: bool) -> Option<BoundingBoxf3> {
        let picked = self.picked()?;
        let axes = self.align_axes(space, to_parent);
        let mut all = BoundingBoxf3::default();
        let boxes = if let (true, Picked::Parts { object, .. }) = (to_parent, &picked) {
            self.align_boxes(&Picked::Copies(vec![(*object, 0)]), axes, true)
        } else {
            self.align_boxes(&picked, axes, to_parent)
        };
        for b in boxes.iter().filter(|b| b.defined) {
            all.merge(b.min);
            all.merge(b.max);
        }
        if let (true, Picked::Copies(copies)) = (to_parent, &picked) {
            let p = &self.plates.plates[self.plates.find_instance(copies[0])?];
            let shape = &self.plates.shapes.bed;
            let mut plate = BoundingBoxf3::default();
            if shape.is_empty() {
                plate.merge([p.origin[0], p.origin[1], 0.]);
                plate.merge([p.origin[0] + self.plates.size[0], p.origin[1] + self.plates.size[1], 0.]);
            }
            shape.iter().for_each(|v| plate.merge([p.origin[0] + v[0], p.origin[1] + v[1], 0.]));
            // Parts stay off the edge.
            plate.min = plate.min.map(|v| v + 0.1);
            plate.max = plate.max.map(|v| v - 0.1);
            plate.max[2] = all.max[2] - 0.1;
            return Some(plate);
        }
        all.defined.then_some(all)
    }
    fn align(
        &mut self,
        places: &Places,
        axis: usize,
        how: Alignment,
        space: Space,
        to_parent: bool,
    ) -> Result<(), String> {
        if !self.can_align(axis, how, to_parent) {
            return Ok(());
        }
        let axes = self.align_axes(space, to_parent);
        let boxes = self.align_boxes(&places.picked, axes, to_parent);
        let parent = if to_parent { self.align_target(space, true) } else { None };
        let copy = self.one_copy(&places.picked, to_parent);
        for (n, by) in alignment_offsets(&boxes, axis, how, parent, copy.is_some())?.into_iter().enumerate() {
            let by = axes[0] * by[0] + axes[1] * by[1] + axes[2] * by[2];
            if let Some((i, k)) = copy {
                let part = self.aligned_parts(&places.picked)[n];
                let o = &mut self.model.objects[i];
                let by = point(o.instances[k].transform.without_offset().inverse(), by);
                o.volumes[part].transform = shift(by).compose(o.volumes[part].transform);
            } else if let Picked::Copies(all) = &places.picked {
                self.model.objects[all[n].0].instances[all[n].1].translate(by.into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn editor() -> Editor {
        let mut e = Editor::default();
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        e
    }
    fn close(a: Vec3d, b: Vec3d) {
        assert!((0..3).all(|i| (a[i] - b[i]).abs() < 1e-5), "{a:?} {b:?}");
    }
    fn offset(e: &Editor, o: usize, k: usize) -> Vec3d {
        e.scene.model.objects[o].instances[k].transform.offset()
    }

    #[test]
    fn the_assembly_view_follows_the_size_only() {
        let mut e = editor();
        e.scene.start_assembly();
        e.change(Edit::Angle(2, 30.), Space::World, true, false).unwrap();
        e.change(Edit::Scale(0, 200.), Space::Object, false, false).unwrap();
        let pose = e.scene.model.objects[0].instances[0].assemble.unwrap().0.decompose().unwrap();
        close(pose.scaling_factor(), [2., 1., 1.]);
        close(pose.angles(), [0.; 3]);
    }
    #[test]
    fn typed_values_change_what_they_say() {
        let mut e = editor();
        let start = e.scene.values(Space::World).unwrap();
        close(start.size, [20.; 3]);
        close(start.scale, [100.; 3]);
        let mut change = |edit, space, uniform| {
            e.change(edit, space, uniform, false).unwrap();
            e.scene.values(space).unwrap()
        };
        assert_eq!(change(Edit::Position(0, 42.5), Space::World, true).position[0], 42.5);
        close(change(Edit::Scale(0, 200.), Space::World, false).size, [40., 20., 20.]);
        let v = change(Edit::Size(1, 30.), Space::World, true);
        close(v.size, [30.; 3]);
        close(v.scale, [150.; 3]);
        // A turned part keeps its size along its own axes.
        let v = change(Edit::Angle(2, 30.), Space::World, true);
        assert!(v.size[0] > 40.);
        close(v.scale, [150.; 3]);
        let v = change(Edit::Scale(2, 50.), Space::Object, false);
        close(v.size, [30., 30., 10.]);
        close(v.position, [0.; 3]);
        let v = change(Edit::ResetScale, Space::Object, true);
        close(v.scale, [100.; 3]);
        close(change(Edit::ResetTurn(None), Space::World, true).angles, [0.; 3]);
        close(change(Edit::Size(0, 99999.), Space::World, true).size, [LARGEST; 3]);
        // The bottom stays on the bed.
        assert!(e.scene.height().abs() < 1e-9);
        // Values that are shown already change nothing.
        let revision = e.revision;
        let shown = e.scene.values(Space::World).unwrap();
        e.change(Edit::Position(0, (shown.position[0] * 100.).round() / 100.), Space::World, true, false).unwrap();
        assert_eq!(e.revision, revision);
    }

    #[test]
    fn copies_turn_alike_and_parts_move_along_their_object() {
        let mut e = editor();
        e.command("add_instance").unwrap();
        let ids: Vec<_> = e.scene.model.objects[0].instances.iter().map(|k| k.id).collect();
        e.scene.focus = Some(ids[1]);
        let other = offset(&e, 0, 0);
        e.change(Edit::Turn(2, 90.), Space::World, true, false).unwrap();
        // A turn about the upright axis is this copy's own. Others follow a tilt.
        let angles = |e: &Editor, k: usize| {
            quaternion_angles(e.scene.model.objects[0].instances[k].transform).map(f64::to_degrees)
        };
        close(angles(&e, 1), [0., 0., 90.]);
        close(angles(&e, 0), [0.; 3]);
        e.change(Edit::Turn(0, 20.), Space::World, true, false).unwrap();
        assert_eq!(offset(&e, 0, 0)[..2], other[..2]);
        let low = |e: &Editor, k: usize| {
            let o = &e.scene.model.objects[0];
            o.instance_bounding_box(&o.instances[k], false)
        };
        assert!(low(&e, 0).size()[2] > 20.5 && low(&e, 0).min[2].abs() < 1e-9 && low(&e, 1).min[2].abs() < 1e-9);

        let mut e = editor();
        e.change(Edit::Turn(2, 90.), Space::World, true, false).unwrap();
        e.scene.focus = Some(e.scene.model.objects[0].volumes[0].id);
        let world = |e: &Editor| {
            let o = &e.scene.model.objects[0];
            o.instances[0].transform.compose(o.volumes[0].transform).offset()
        };
        let from = world(&e);
        let v = e.scene.values(Space::Object).unwrap();
        assert_eq!(v.title, "Volume operations");
        e.change(Edit::Position(0, v.position[0] + 5.), Space::Object, true, false).unwrap();
        close(world(&e), [from[0], from[1] + 5., from[2]]);
        let v = e.scene.values(Space::World).unwrap();
        e.change(Edit::Position(0, v.position[0] + 5.), Space::World, true, false).unwrap();
        close(world(&e), [from[0] + 5., from[1] + 5., from[2]]);
        e.change(Edit::Scale(0, 50.), Space::Part, false, false).unwrap();
        close(e.scene.values(Space::Part).unwrap().scale, [50., 100., 100.]);
        close(e.scene.values(Space::World).unwrap().size, [20., 10., 20.]);
    }

    #[test]
    fn several_parts_act_together() {
        let mut e = editor();
        let path = Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj");
        e.edit(|s| {
            for _ in 0..2 {
                let copy = s.model.objects[0].duplicate().volumes.remove(0);
                s.model.objects[0].volumes.push(copy);
            }
            for (k, x) in [0., 30., 80.].into_iter().enumerate() {
                s.model.objects[0].volumes[k].transform.set_offset([x, 0., 0.]);
            }
            Ok(())
        })
        .unwrap();
        let ids: Vec<_> = e.scene.model.objects[0].volumes.iter().map(|v| v.id).collect();
        let xs = |e: &Editor| -> Vec<_> {
            e.scene.model.objects[0].volumes.iter().map(|v| (v.transform.offset()[0] * 1e6).round() / 1e6).collect()
        };
        e.scene.choose(0, ids[1], false);
        e.scene.choose(0, ids[2], true);
        assert_eq!(e.scene.chosen(), [ids[1], ids[2]]);
        let v = e.scene.values(Space::World).unwrap();
        close(v.size, [70., 20., 20.]);
        // The third part stays where it is.
        e.change(Edit::Position(0, v.position[0] + 5.), Space::World, true, false).unwrap();
        assert_eq!(xs(&e), [0., 35., 85.]);
        e.change(Edit::Align(0, Alignment::Min), Space::World, true, false).unwrap();
        assert_eq!(xs(&e), [0., 35., 35.]);
        e.command("undo").unwrap();
        e.command("undo").unwrap();
        // Half a turn swaps them about their common middle.
        e.change(Edit::Turn(2, 180.), Space::World, true, false).unwrap();
        assert_eq!(xs(&e), [0., 80., 30.]);
        e.command("undo").unwrap();
        e.edit(|s| s.mirror(0)).unwrap();
        assert_eq!(xs(&e), [0., 80., 30.]);
        e.command("undo").unwrap();
        // Copies keep their distance, also beside another object.
        e.command("copy").unwrap();
        e.command("paste").unwrap();
        assert_eq!(xs(&e), [0., 30., 80., 30., 80.]);
        assert_eq!(e.scene.chosen().len(), 2);
        e.load(path).unwrap();
        e.edit(|s| {
            s.model.objects[1].input_file = "another".into();
            Ok(())
        })
        .unwrap();
        e.command("paste").unwrap();
        let o = &e.scene.model.objects[1];
        let x = |k: usize| o.volumes[k].transform.offset()[0];
        assert!((x(2) - x(1) - 50.).abs() < 1e-6 && (x(1) - x(0) - 20.).abs() < 1e-3, "{} {} {}", x(0), x(1), x(2));
        e.command("delete_selected").unwrap();
        assert_eq!(e.scene.model.objects[1].volumes.len(), 1);
        // Of an object's parts one stays, and its settings become the object's.
        e.edit(|s| {
            s.model.objects[0].volumes[0].config.insert("wall_loops", orca_config::Value::Int(7));
            Ok(())
        })
        .unwrap();
        for (k, v) in e.scene.model.objects[0].volumes.iter().map(|v| v.id).enumerate().collect::<Vec<_>>() {
            e.scene.choose(0, v, k > 0);
        }
        e.command("delete_selected").unwrap();
        assert_eq!(e.scene.model.objects[0].volumes.len(), 1);
        assert!(e.scene.model.objects[0].config.has("wall_loops"));
        e.command("undo").unwrap();
        // A second click takes a part out again, the last one stays.
        e.scene.choose(0, ids[0], false);
        e.scene.choose(0, ids[1], true);
        e.scene.choose(0, ids[0], true);
        e.scene.choose(0, ids[1], true);
        assert_eq!(e.scene.chosen(), [ids[1]]);
        // Copies and parts do not mix.
        let copy = e.scene.model.objects[0].instances[0].id;
        e.scene.choose(0, copy, true);
        assert_eq!(e.scene.chosen(), [copy]);
    }

    #[test]
    fn things_align_and_spread() {
        let mut e = editor();
        for _ in 0..2 {
            e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        }
        e.edit(|s| {
            for (i, x) in [10., 35., 100.].into_iter().enumerate() {
                s.model.objects[i].instances[0].transform.set_offset([x, 20. + 30. * i as f64, 10.]);
            }
            s.selected = [0, 1, 2].into();
            s.focus = None;
            Ok(())
        })
        .unwrap();
        let xs = |e: &Editor| [0, 1, 2].map(|i| offset(e, i, 0)[0]);
        let before = xs(&e);
        e.change(Edit::Align(0, Alignment::Distribute), Space::World, true, false).unwrap();
        assert!((xs(&e)[1] - (before[0] + before[2]) / 2.).abs() < 1e-9, "{:?}", xs(&e));
        e.change(Edit::Align(0, Alignment::Max), Space::World, true, false).unwrap();
        assert!(xs(&e).iter().all(|x| (x - before[2]).abs() < 1e-9));
        // On the plate they keep their distances and stay off its edge.
        e.change(Edit::Align(1, Alignment::Min), Space::World, true, true).unwrap();
        let low = e.scene.model.objects[0].bounding_box_exact().min[1];
        assert!((low - 0.1).abs() < 1e-9, "{low}");
        assert!((offset(&e, 2, 0)[1] - offset(&e, 0, 0)[1] - 60.).abs() < 1e-9);
        assert_eq!(e.scene.align_count(2, true), Err("Aligning to the plate is available in X and Y only"));
        assert!(e.scene.align_count(2, false).unwrap_err().starts_with("Turn off Auto-Drop"));
        assert!(!e.scene.can_align(2, Alignment::Min, false));
        for o in &mut e.scene.model.objects {
            o.auto_drop = false;
        }
        e.change(Edit::Position(2, 5.), Space::World, true, false).unwrap();
        assert!(e.scene.can_align(2, Alignment::Min, false) && e.scene.can_drop());
        e.change(Edit::Drop, Space::World, true, false).unwrap();
        assert!(!e.scene.can_drop());
    }

    #[test]
    fn the_smallest_sphere_holds_the_corners() {
        let e = editor();
        let (center, radius) = e.scene.sphere().unwrap();
        close(center.into(), e.scene.model.objects[0].bounding_box_exact().center());
        assert!((radius - 300f64.sqrt()).abs() < 1e-4, "{radius}");
        // A quarter turn of a part of twice the size, as the original shows it.
        let t = assemble_transform([0.; 3], [0., 0., 90f64.to_radians()], [2.; 3], [1.; 3]);
        let shown = quaternion_angles(t)[2].to_degrees();
        assert!((shown - 106.2602).abs() < 1e-3, "{shown}");
    }
}
