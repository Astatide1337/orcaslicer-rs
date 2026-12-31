use super::*;
use orca_edit::{Connector, ConnectorShape::*};
use orca_geometry::{Point, Scale};

#[derive(Default)]
pub(super) struct Invalid {
    pub outside_contour: Vec<usize>,
    pub outside_object: Vec<usize>,
    pub overlap: bool,
}

impl Joinery {
    fn current(&self, kind: ConnectorKind) -> Connector {
        let [x, y] = self.xy;
        Connector {
            kind,
            style: if self.tapered && kind == ConnectorKind::Plug {
                orca_edit::ConnectorStyle::Frustum
            } else {
                orca_edit::ConnectorStyle::Prism
            },
            shape: if kind == ConnectorKind::Snap { Circle } else { [Triangle, Square, Hexagon, Circle][self.shape] },
            position: [x, y, 0.],
            rotation: Transformation::default(),
            radius: self.radius,
            height: self.height,
            radius_tolerance: self.radial,
            height_tolerance: self.tolerance,
            z_angle: 0.,
        }
    }
    pub(super) fn add_pin(&mut self, kind: ConnectorKind) {
        self.placed.push(self.current(kind));
    }
    /// The right button takes away the connector under it.
    pub(super) fn remove_at(&mut self, [x, y]: [f64; 2]) {
        let at = |c: &Connector| (c.position[0] - x).hypot(c.position[1] - y);
        if let Some(i) = self.placed.iter().rposition(|c| at(c) <= f64::from(c.radius)) {
            self.placed.remove(i);
        }
    }
    /// The connectors that are out of the cut contour or of the object, and whether any overlap.
    pub(super) fn invalid(&self, o: &orca_model::ModelObject, plane: Transformation) -> Invalid {
        let contours = orca_edit::cut_contours(o, 0, plane);
        let inside = |x, y| {
            let q = Point::new(Scale::Standard.scaled(x), Scale::Standard.scaled(y));
            contours.iter().any(|p| p.contains(q, true))
        };
        let bounds = o.raw_bounding_box();
        let mut out = Invalid::default();
        for (i, c) in self.placed.iter().enumerate() {
            let [x, y, _] = c.position;
            let b = c.placement_bounds(plane, 0.3, 0.15);
            if !inside(x, y) || perimeter(c).any(|[a, b, _]| !inside(a, b)) {
                out.outside_contour.push(i);
            } else if !bounds.as_ref().is_some_and(|all| all.contains(b.min) && all.contains(b.max)) {
                out.outside_object.push(i);
            }
            let close = |p: &Connector| {
                (DVec3::from(p.position) - DVec3::from(c.position)).length() < f64::from(p.radius + c.radius)
            };
            out.overlap |= self.placed[..i].iter().any(close);
        }
        out
    }
    pub(super) fn prepare(&self, o: &orca_model::ModelObject, plane: Transformation) -> Result<Vec<Connector>, String> {
        let invalid = self.invalid(o, plane);
        if let Some(i) = invalid.outside_contour.first() {
            return Err(format!("Connector {} is outside the cut contour", i + 1));
        }
        if let Some(i) = invalid.outside_object.first() {
            return Err(format!("Connector {} is outside the object bounds", i + 1));
        }
        if invalid.overlap {
            return Err("Some connectors are overlapped".into());
        }
        let mut pins = self.placed.clone();
        for c in &mut pins {
            if c.kind == ConnectorKind::Dowel {
                c.height *= 2.;
            } else {
                c.position[2] = 0.5 * f64::from(c.height);
            }
            c.position = plane.transform_point(c.position);
            c.rotation = plane.without_offset();
        }
        Ok(pins)
    }
}

// Preserve GLGizmoCut3D::is_outside_of_cut_contour's float accumulation.
pub(super) fn perimeter(c: &Connector) -> impl Iterator<Item = [f64; 3]> + '_ {
    let n = match c.shape {
        Triangle => 3,
        Square => 4,
        Circle => 60,
        Hexagon => 6,
    };
    let step = (std::f64::consts::TAU / n as f64) as f32;
    std::iter::successors(Some(0f32), move |a| Some(a + step))
        .take_while(|a| f64::from(*a) < std::f64::consts::TAU)
        .map(|a| [c.position[0] - f64::from(c.radius * a.sin()), c.position[1] + f64::from(c.radius * a.cos()), 0.])
}

/// Intersect the pointer ray with the cut plane, not the visible front face.
pub(super) fn plane_hit(m: Mat4, p: V2, offset: DVec3, plane: Transformation) -> Option<[f64; 2]> {
    let inv = m.inverse();
    let local = plane.inverse();
    let [a, b] = [0., 1.]
        .map(|z| DVec3::from(local.transform_point((inv.project_point3(p.extend(z)).as_dvec3() - offset).to_array())));
    let t = -a.z / (b.z - a.z);
    (0.0..=1.0).contains(&t).then(|| a.lerp(b, t).truncate().to_array())
}
