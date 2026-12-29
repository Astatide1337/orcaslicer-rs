use super::*;
use orca_edit::{Connector, ConnectorShape::*};
use orca_geometry::{Point, Scale};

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
    pub(super) fn pins(&self, kind: ConnectorKind) -> impl Iterator<Item = Connector> + '_ {
        self.placed.iter().copied().chain(std::iter::once(self.current(kind)))
    }
    pub(super) fn add_pin(&mut self, kind: ConnectorKind) {
        self.placed.push(self.current(kind));
        self.xy[0] += 3. * f64::from(self.radius);
    }
    pub(super) fn prepare(
        &self,
        kind: ConnectorKind,
        o: &orca_model::ModelObject,
        plane: Transformation,
    ) -> Result<Vec<Connector>, String> {
        let contours = orca_edit::cut_contours(o, 0, plane);
        let bounds = o.raw_bounding_box().ok_or("Empty object")?;
        let inside = |x, y| {
            let q = Point::new(Scale::Standard.scaled(x), Scale::Standard.scaled(y));
            contours.iter().any(|p| p.contains(q, true))
        };
        let mut pins: Vec<_> = self.pins(kind).collect();
        for (i, c) in pins.iter().enumerate() {
            let [x, y, _] = c.position;
            if !inside(x, y) || perimeter(c).any(|[a, b, _]| !inside(a, b)) {
                return Err(format!("Connector {} is outside the cut contour", i + 1));
            }
            let b = c.placement_bounds(plane, 0.3, 0.15);
            if !bounds.contains(b.min) || !bounds.contains(b.max) {
                return Err(format!("Connector {} is outside the object bounds", i + 1));
            }
            if pins[..i]
                .iter()
                .any(|p| (DVec3::from(p.position) - DVec3::from(c.position)).length() < f64::from(p.radius + c.radius))
            {
                return Err(format!("Connector {} overlaps another connector", i + 1));
            }
        }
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
