use super::*;
use orca_edit::{Connector, ConnectorShape::*};
use orca_geometry::{Point, Scale};

const SHAPES: [orca_edit::ConnectorShape; 4] = [Triangle, Square, Hexagon, Circle];
/// Stands for sizes that differ: `UndefFloat`
const MIXED: f32 = -999.;

#[derive(Default)]
pub(super) struct Invalid {
    pub outside_contour: Vec<usize>,
    pub outside_object: Vec<usize>,
    pub overlap: bool,
    /// All of them
    pub which: Vec<usize>,
}

/// The plane of a cut, and the mesh, place and kind of each part.
pub(super) type CutKey = (Transformation, Vec<(usize, Transformation, orca_model::ModelVolumeType)>);

impl Joinery {
    fn current(&self, kind: ConnectorKind) -> Connector {
        let [x, y] = self.xy;
        Connector {
            kind,
            style: if self.tapered == Some(true) && kind == ConnectorKind::Plug {
                orca_edit::ConnectorStyle::Frustum
            } else {
                orca_edit::ConnectorStyle::Prism
            },
            shape: if kind == ConnectorKind::Snap { Circle } else { SHAPES[self.shape.unwrap_or(3)] },
            position: [x, y, 0.],
            rotation: Transformation::default(),
            radius: self.radius,
            height: self.height,
            radius_tolerance: self.radial,
            height_tolerance: self.tolerance,
            z_angle: self.angle,
        }
    }
    /// Places a connector and leaves it as the only selected one.
    pub(super) fn add_pin(&mut self, kind: ConnectorKind) {
        self.known();
        self.placed.push(self.current(kind));
        self.selected = vec![false; self.placed.len()];
        self.selected[self.placed.len() - 1] = true;
    }
    fn under(&self, [x, y]: [f64; 2]) -> Option<usize> {
        let at = |c: &Connector| (c.position[0] - x).hypot(c.position[1] - y);
        self.placed.iter().rposition(|c| at(c) <= f64::from(c.radius))
    }
    /// The left button: selects the connector under it (Shift adds, Alt takes out of the selection), or places one.
    pub(super) fn click(&mut self, xy: [f64; 2], shift: bool, alt: bool) {
        self.selected.resize(self.placed.len(), false);
        match self.under(xy) {
            Some(i) => {
                if !shift && !alt {
                    self.selected.fill(false);
                }
                self.selected[i] = !alt;
                self.show_selected();
            }
            None if !shift && !alt => {
                self.xy = xy;
                self.add_pin(self.kind.unwrap_or(ConnectorKind::Plug));
            }
            None => (),
        }
    }
    /// The panel shows what the selected connectors have in common.
    pub(super) fn show_selected(&mut self) {
        let mut all = self.placed.iter().zip(&self.selected).filter(|(_, s)| **s).map(|(c, _)| c);
        let Some(first) = all.next() else { return };
        self.kind = Some(first.kind);
        self.tapered = Some(first.style == orca_edit::ConnectorStyle::Frustum);
        self.shape = SHAPES.iter().position(|s| *s == first.shape);
        (self.radius, self.height, self.angle) = (first.radius, first.height, first.z_angle);
        (self.radial, self.tolerance) = (first.radius_tolerance, first.height_tolerance);
        for c in all {
            self.kind = self.kind.filter(|_| c.kind == first.kind);
            self.tapered = self.tapered.filter(|_| c.style == first.style);
            self.shape = self.shape.filter(|_| c.shape == first.shape);
            for (shown, a, b) in [
                (&mut self.radius, first.radius, c.radius),
                (&mut self.height, first.height, c.height),
                (&mut self.angle, first.z_angle, c.z_angle),
                (&mut self.radial, first.radius_tolerance, c.radius_tolerance),
                (&mut self.tolerance, first.height_tolerance, c.height_tolerance),
            ] {
                if a != b {
                    *shown = MIXED;
                }
            }
        }
    }
    /// `validate_connector_settings`: what differed gets its first value back.
    pub(super) fn known(&mut self) {
        for (value, first) in [
            (&mut self.height, 3.),
            (&mut self.tolerance, 0.1),
            (&mut self.radius, 1.25),
            (&mut self.radial, 0.),
            (&mut self.angle, 0.),
        ] {
            if *value < 0. {
                *value = first;
            }
        }
        self.kind.get_or_insert(ConnectorKind::Plug);
        self.tapered.get_or_insert(false);
        self.shape.get_or_insert(3);
    }
    /// `apply_selected_connectors`
    pub(super) fn apply(&mut self, change: impl Fn(&mut Connector)) {
        self.placed.iter_mut().zip(&self.selected).filter(|(_, s)| **s).for_each(|(c, _)| change(c));
    }
    /// Gives the selected connectors the type, style and shape of the panel, as far as they are known.
    pub(super) fn apply_look(&mut self) {
        let (kind, tapered, shape) = (self.kind, self.tapered, self.shape);
        self.apply(|c| {
            c.kind = kind.unwrap_or(c.kind);
            c.shape = shape.map_or(c.shape, |i| SHAPES[i]);
            c.style = match tapered {
                Some(true) => orca_edit::ConnectorStyle::Frustum,
                Some(false) => orca_edit::ConnectorStyle::Prism,
                None => c.style,
            };
        });
    }
    pub(super) fn hold(&mut self, xy: [f64; 2]) {
        self.held = self.under(xy);
        if let Some(i) = self.held
            && self.selected.get(i) != Some(&true)
        {
            self.click(xy, false, false);
        }
    }
    pub(super) fn drag_held(&mut self, [x, y]: [f64; 2]) {
        if let Some(c) = self.held.and_then(|i| self.placed.get_mut(i)) {
            c.position = [x, y, c.position[2]];
        }
    }
    pub(super) fn select_all(&mut self) {
        self.selected = vec![true; self.placed.len()];
        self.show_selected();
    }
    pub(super) fn delete_selected(&mut self) {
        self.selected.resize(self.placed.len(), false);
        let mut selected = self.selected.iter();
        self.placed.retain(|_| selected.next() != Some(&true));
        self.selected = vec![false; self.placed.len()];
    }
    /// The right button takes away the connector under it.
    pub(super) fn remove_at(&mut self, xy: [f64; 2]) {
        if let Some(i) = self.under(xy) {
            self.placed.remove(i);
            self.selected.resize(self.placed.len(), false);
            self.selected.fill(false);
        }
    }
    /// What the plane cuts of an object, kept until it or a part changes.
    pub(super) fn slice(
        &self,
        o: &orca_model::ModelObject,
        plane: Transformation,
    ) -> Arc<Vec<orca_geometry::ExPolygon>> {
        let parts = o.volumes.iter().map(|v| (Arc::as_ptr(&v.mesh) as usize, v.transform, v.kind)).collect();
        let key = (plane, parts);
        let mut kept = self.cut_out.borrow_mut();
        match &*kept {
            Some((at, areas)) if *at == key => areas.clone(),
            _ => {
                let areas = Arc::new(orca_edit::cut_contours(o, 0, plane));
                *kept = Some((key, areas.clone()));
                areas
            }
        }
    }
    /// The connectors that are out of the cut contour or of the object, and whether any overlap.
    pub(super) fn invalid(&self, o: &orca_model::ModelObject, plane: Transformation) -> Invalid {
        let mut out = Invalid::default();
        if self.placed.is_empty() {
            return out;
        }
        let contours = self.slice(o, plane);
        let inside = |x, y| {
            let q = Point::new(Scale::Standard.scaled(x), Scale::Standard.scaled(y));
            contours.iter().any(|p| p.contains(q, true))
        };
        let bounds = o.raw_bounding_box();
        for (i, c) in self.placed.iter().enumerate() {
            let [x, y, _] = c.position;
            let b = c.placement_bounds(plane, self.snap_space, self.snap_bulge);
            let close = |p: &Connector| {
                (DVec3::from(p.position) - DVec3::from(c.position)).length() < f64::from(p.radius + c.radius)
            };
            if !inside(x, y) || perimeter(c).any(|[a, b, _]| !inside(a, b)) {
                out.outside_contour.push(i);
            } else if !bounds.as_ref().is_some_and(|all| all.contains(b.min) && all.contains(b.max)) {
                out.outside_object.push(i);
            } else if self.placed.iter().enumerate().any(|(k, p)| k != i && close(p)) {
                out.overlap = true;
            } else {
                continue;
            }
            out.which.push(i);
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
    // In perspective the depth of 1 is infinitely far.
    let [a, b] = [0., 0.5]
        .map(|z| DVec3::from(local.transform_point((inv.project_point3(p.extend(z)).as_dvec3() - offset).to_array())));
    let t = -a.z / (b.z - a.z);
    (t >= 0.).then(|| a.lerp(b, t).truncate().to_array())
}

/// `has_valid_groove`: the flaps must not cross, and each edge of each groove must run into the object.
pub(super) fn groove_fits(o: &orca_model::ModelObject, plane: Transformation, g: Groove) -> bool {
    let width = f64::from(g.width);
    let (depth, flap) = (f64::from(g.depth), f64::from(g.flap_angle));
    if -2. * depth / flap.tan() > width {
        return false;
    }
    let length = if flap.abs() < 1e-4 { depth } else { depth / flap.sin() };
    let (neck, mouth) = (0.5 * width, 0.5 * (width + 2. * length * flap.cos()));
    let height = 0.5 * 1.5 * (1.5 * f64::from(g.radius));
    let taper = height * f64::from(g.angle).tan();
    let (near, far, narrow) = (neck + taper, mouth + taper, mouth - taper);
    let step = f64::from(g.gap) + 2. * near.max(far);
    let z = 0.5 * depth;
    let model = o.volumes.iter().filter(|v| v.is_model_part());
    let triangles: Vec<[DVec3; 3]> = model
        .flat_map(|v| {
            let place = o.instances[0].transform.without_offset().compose(v.transform);
            let at = move |i: usize| DVec3::from(place.transform_point(v.mesh.vertices()[i].map(f64::from)));
            v.mesh.indices().iter().map(move |t| t.map(at))
        })
        .collect();
    (0..g.count).all(|i| {
        let x = (i as f64 - 0.5 * (g.count as f64 - 1.)) * step;
        [-1., 1.].into_iter().all(|side| {
            [(far, narrow, z), (near, far, -z)].into_iter().all(|(from, to, z)| {
                let ends = [[side * from + x, -height, z], [side * to + x, height, z]];
                let [a, b] = ends.map(|p| DVec3::from(plane.transform_point(p)));
                triangles.iter().any(|t| crosses(a, b - a, *t))
            })
        })
    })
}

/// Whether the line through `from` along `along` meets the triangle.
fn crosses(from: DVec3, along: DVec3, [a, b, c]: [DVec3; 3]) -> bool {
    let (ab, ac) = (b - a, c - a);
    let p = along.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-12 {
        return false;
    }
    let s = from - a;
    let u = s.dot(p) / det;
    let v = along.dot(s.cross(ab)) / det;
    u >= -1e-9 && v >= -1e-9 && u + v <= 1. + 1e-9
}
