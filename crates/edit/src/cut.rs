//! CutUtils.cpp. Work on copies so cancellation leaves the original intact.
use orca_geometry::{BoundingBoxf3, Transformation as Matrix, assemble_transform};
use orca_mesh::{IndexedTriangleSet as Mesh, determinant, slicer::cut_mesh_capped};
use orca_model::{ModelObject as Object, ModelVolume as Volume, ModelVolumeType as Kind, TriangleSelector};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct CutSide {
    pub keep: bool,
    pub flip: bool,
    pub place: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub instance: usize,
    /// Offset relative to the selected instance and orientation of the plane.
    pub plane: Matrix,
    pub upper: CutSide,
    pub lower: CutSide,
    pub as_parts: bool,
    pub keep_paint: bool,
    pub create_dowels: bool,
    /// First newly inserted connector. Earlier connectors have already been processed.
    pub connector_start: Option<usize>,
}

fn rotation(angles: [f64; 3]) -> Matrix {
    assemble_transform([0.; 3], angles, [1.; 3], [1.; 3])
}

fn empty(source: &Object) -> Object {
    let mut obj = source.duplicate();
    obj.volumes.clear();
    obj.input_file.clear();
    obj
}

fn reset(obj: &mut Object, index: usize, placement: Matrix) {
    let basis = obj.instances[index].transform.without_scaling_factor().linear();
    for (i, instance) in obj.instances.iter_mut().enumerate() {
        let mut pose = placement;
        if i != index {
            let other = instance.transform.without_scaling_factor().linear();
            let dot = |j: usize| other[j][0] * basis[0][0] + other[j][1] * basis[0][1] + other[j][2] * basis[0][2];
            pose = rotation([0., 0., dot(1).atan2(dot(0))]).compose(pose);
        }
        pose.set_offset(instance.transform.offset());
        instance.transform = pose;
    }
}

fn transformed(v: &Volume, t: Matrix) -> Mesh {
    let mut mesh = (*v.mesh).clone();
    mesh.transform(t, false);
    if determinant(t) < 0. {
        mesh.flip_triangles();
    }
    mesh
}

fn add(obj: &mut Object, v: &Volume, mut mesh: Mesh, plane: Matrix, suffix: &str) {
    if mesh.indices().is_empty() {
        return;
    }
    mesh.transform(plane, false);
    let part = obj.add_volume(mesh, v.kind);
    part.name = format!("{}{suffix}", v.name);
    part.material_id.clone_from(&v.material_id);
    part.config.clone_from(&v.config);
    part.cut_info.clone_from(&v.cut_info);
    part.from_upper = !v.is_model_part() || suffix != "_B";
}

fn bounds(v: &Volume, t: Matrix) -> BoundingBoxf3 {
    let mut b = BoundingBoxf3::default();
    for p in v.mesh.vertices() {
        b.merge(t.transform_point(p.map(f64::from)));
    }
    b
}

fn restore(source: &Object, instance: Matrix, objects: &mut [Object]) {
    for src in source.volumes.iter().filter(|v| v.is_model_part() && !v.mesh.indices().is_empty()) {
        let channels = [&src.supported_facets, &src.seam_facets, &src.mmu_segmentation_facets, &src.fuzzy_skin_facets];
        if channels.iter().all(|p| p.is_empty()) {
            continue;
        }
        let mesh = transformed(src, instance.compose(src.transform));
        for dst in objects.iter_mut().flat_map(|o| &mut o.volumes).filter(|v| v.is_model_part() && v.cut_info.is_none())
        {
            let mut shift = Matrix::default();
            shift.set_offset(dst.source.mesh_offset);
            let targets = [
                &mut dst.supported_facets,
                &mut dst.seam_facets,
                &mut dst.mmu_segmentation_facets,
                &mut dst.fuzzy_skin_facets,
            ];
            for (paint, target) in channels.into_iter().zip(targets) {
                if !paint.is_empty() {
                    let mapped = TriangleSelector::remap_painting(&mesh, paint, &dst.mesh, shift, Some(target));
                    if !mapped.is_empty() {
                        *target = mapped;
                    }
                }
            }
        }
    }
}

impl Cut {
    fn finish(self, parts: [Object; 2], inverse: Matrix) -> Vec<Object> {
        let mut result = vec![];
        for (i, mut obj) in parts.into_iter().enumerate() {
            let side = [self.upper, self.lower][i];
            if !side.keep || obj.volumes.is_empty() {
                continue;
            }
            let mut placement = Matrix::default();
            if side.flip || (i == 1 && side.place) {
                placement = rotation([PI, 0., 0.]);
            }
            if side.place {
                placement = placement.compose(inverse);
            }
            reset(&mut obj, self.instance, placement);
            let instance = &obj.instances[self.instance];
            let b = obj.instance_bounding_box(instance, false);
            let before = obj.volumes.len();
            obj.volumes.retain(|v| {
                v.is_model_part()
                    || v.cut_info.is_some()
                    || b.intersects(bounds(v, instance.transform.compose(v.transform)))
            });
            if obj.volumes.len() < before {
                collapse(&mut obj);
            }
            result.push(obj);
        }
        result
    }
    /// Return false from progress to cancel between volumes.
    pub fn perform_with_plane(
        self,
        source: &Object,
        mut progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<Vec<Object>, &'static str> {
        let instance = source.instances.get(self.instance).ok_or("missing cut instance")?.matrix(true);
        if !self.upper.keep && !self.lower.keep {
            return Ok(vec![]);
        }
        if self.as_parts && !self.upper.keep {
            return Err("keeping parts requires an upper object");
        }
        let mut upper = empty(source);
        let mut lower = empty(source);
        let inverse = Matrix::from_linear(self.plane.decompose().ok_or("invalid cut plane")?.rotation).inverse();
        let mut shift = Matrix::default();
        shift.set_offset(self.plane.offset().map(|x| -x));
        let to_plane = inverse.compose(shift);
        let mut dowels = vec![];
        let count = source.volumes.len();
        for (i, v) in source.volumes.iter().enumerate() {
            if !progress(i, count) {
                return Err("cut cancelled");
            }
            if v.mesh.indices().is_empty() {
                continue;
            }
            if !v.is_model_part() {
                if self.connector_start.is_some_and(|first| i >= first) {
                    if self.as_parts {
                        return Err("connectors require separate objects");
                    }
                    connector(source, v, self, to_plane, (&mut upper, &mut lower, &mut dowels))?;
                    continue;
                }
                let mut modifier = copy_volume(v);
                modifier.transform = instance.compose(v.transform);
                let bb = bounds(v, to_plane.compose(modifier.transform));
                if self.as_parts || bb.max[2] >= 0. {
                    upper.volumes.push(copy_volume(&modifier));
                }
                if !self.as_parts && bb.min[2] <= 0. {
                    lower.volumes.push(modifier);
                }
                continue;
            }
            let mesh = transformed(v, to_plane.compose(instance).compose(v.transform));
            let (a, b) = cut_mesh_capped(&mesh, 0., Default::default());
            add(&mut upper, v, a, self.plane, if self.as_parts { "_A" } else { "" });
            if self.lower.keep {
                if self.as_parts {
                    add(&mut upper, v, b, self.plane, "_B")
                } else {
                    add(&mut lower, v, b, self.plane, "")
                }
            }
        }
        let mut result = if self.as_parts {
            reset(&mut upper, self.instance, Matrix::default());
            vec![upper]
        } else {
            self.finish([upper, lower], inverse)
        };
        if self.keep_paint {
            restore(source, instance, &mut result);
        }
        result.extend(dowels);
        if !progress(count, count) {
            return Err("cut cancelled");
        }
        Ok(result)
    }
}

fn copy_volume(v: &Volume) -> Volume {
    let mut copy = v.clone();
    copy.id = orca_model::ObjectId::allocate(14);
    copy
}

fn connector(
    source: &Object,
    v: &Volume,
    cut: Cut,
    to_plane: Matrix,
    outputs: (&mut Object, &mut Object, &mut Vec<Object>),
) -> Result<(), &'static str> {
    let (upper, lower, dowels) = outputs;
    let info = v.cut_info.as_ref().ok_or("missing connector dimensions")?;
    let mut hole = copy_volume(v);
    let basis = v.transform.decompose().ok_or("invalid connector transform")?;
    let mut scale = basis.scaling_factor();
    scale[0] += info.radius_tolerance as f64;
    scale[1] += info.radius_tolerance as f64;
    scale[2] += info.height_tolerance as f64;
    match info.connector_type {
        0 | 2 => {
            if info.connector_type == 2 {
                let mut temp = Object::default();
                temp.add_volume(orca_mesh::its_make_cylinder(1., 1., PI / 180.), Kind::NegativeVolume);
                hole = temp.volumes.pop().unwrap();
                hole.transform = v.transform;
                hole.name.clone_from(&v.name);
                hole.cut_info.clone_from(&v.cut_info);
            }
            scale[2] += 0.05;
            let offset =
                rotation(basis.angles()).transform_point([0., 0., 0.5 * (info.height_tolerance as f64 - 0.05)]);
            hole.transform.set_offset(std::array::from_fn(|i| v.transform.offset()[i] + offset[i]));
            hole.transform.set_scaling_factor(scale);
            upper.volumes.push(hole);
            let mut plug = copy_volume(v);
            plug.kind = Kind::ModelPart;
            lower.volumes.push(plug);
        }
        1 => {
            if cut.create_dowels {
                let mut obj = empty(source);
                let mut pin = copy_volume(v);
                pin.kind = Kind::ModelPart;
                pin.transform.set_rotation([0.; 3]);
                pin.transform.matrix[2][3] = 0.;
                obj.name.push_str(&format!("-Dowel-{}", pin.name));
                obj.volumes.push(pin);
                reset(&mut obj, cut.instance, Matrix::default());
                dowels.push(obj);
            }
            hole.transform.set_scaling_factor(scale);
            let mesh = transformed(&hole, to_plane.compose(hole.transform));
            let a = cut_mesh_capped(&mesh, -0.05, Default::default()).0;
            let b = cut_mesh_capped(&mesh, 0.05, Default::default()).1;
            add(upper, v, a, cut.plane, "_A");
            add(lower, v, b, cut.plane, "_B");
        }
        _ => return Err("unknown connector type"),
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Groove {
    pub depth: f32,
    pub width: f32,
    pub flap_angle: f32,
    pub angle: f32,
    pub depth_tolerance: f32,
    pub width_tolerance: f32,
    pub count: usize,
    pub gap: f32,
    pub radius: f32,
}

impl Groove {
    pub fn outer_width(self) -> f32 {
        let flap = self.flap_angle;
        let length = if self.flap_angle.abs() < 1e-4 { self.depth as f64 } else { (self.depth / flap.sin()) as f64 };
        let neck = (0.5 * self.width) as f64;
        let mouth = 0.5 * (self.width as f64 + 2. * length * flap.cos() as f64);
        let taper = (0.5 * (1.5 * (1.5 * self.radius))) as f64 * self.angle.tan() as f64;
        (2. * (mouth + taper).max(neck + taper)) as f32
    }
}

fn merge_solids(obj: &mut Object) {
    let mut mesh = Mesh::default();
    obj.volumes.retain(|v| {
        if !v.is_model_part() || v.cut_info.is_some() {
            return true;
        }
        let mut m = (*v.mesh).clone();
        m.transform(v.transform, false);
        mesh.merge(&m);
        false
    });
    if !mesh.indices().is_empty() {
        let name = obj.name.clone();
        obj.add_volume(mesh, Kind::ModelPart).name = name;
        collapse(obj);
        obj.volumes.sort_by_key(|v| v.kind as i32);
    }
}

impl Cut {
    /// Cut a temporary object into the retained side and the other side.
    fn partition(self, obj: &mut Object, plane: Matrix, keep_upper: bool) -> Result<Vec<Volume>, &'static str> {
        let side = CutSide { keep: true, flip: false, place: false };
        let cut = Self { plane, upper: side, lower: side, as_parts: true, keep_paint: false, ..self };
        let parts = cut.perform_with_plane(obj, |_, _| true)?.remove(0);
        let (mut retained, mut rest): (Vec<_>, Vec<_>) =
            parts.volumes.into_iter().filter(Volume::is_model_part).partition(|v| v.from_upper == keep_upper);
        for v in retained.iter_mut().chain(&mut rest) {
            v.from_upper = true;
        }
        obj.volumes = retained;
        reset(obj, self.instance, Matrix::default());
        Ok(rest)
    }

    pub fn perform_with_groove(
        self,
        source: &Object,
        g: Groove,
        mut progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<Vec<Object>, &'static str> {
        if g.count == 0 || g.flap_angle == 0. || !g.outer_width().is_finite() {
            return Err("invalid groove");
        }
        let instance = source.instances.get(self.instance).ok_or("missing cut instance")?.matrix(true);
        let mut upper = empty(source);
        let mut lower = empty(source);
        upper.name.push_str("_A");
        lower.name.push_str("_B");
        let mut middle = source.clone();
        let translate = |x, z| {
            let mut t = Matrix::default();
            t.set_offset(self.plane.without_offset().transform_point([x, 0., z]));
            t
        };
        let half = 0.5 * g.depth as f64;
        if !progress(0, g.count + 1) {
            return Err("cut cancelled");
        }
        upper.volumes = self.partition(&mut middle, translate(0., half).compose(self.plane), false)?;
        lower.volumes = self.partition(&mut middle, translate(0., -half).compose(self.plane), true)?;
        let width = g.outer_width();
        let shift = 0.5 * (g.width + g.depth / g.flap_angle.tan()) as f64;
        for i in 0..g.count {
            if !progress(i + 1, g.count + 1) {
                return Err("cut cancelled");
            }
            let mut slot = middle.clone();
            let x = (-0.5 * ((g.count - 1) as f32) + i as f32) * (g.gap + width);
            let boundary =
                |pos: f32| translate(pos as f64, 0.).compose(self.plane).compose(rotation([0., PI / 2., 0.]));
            if i > 0 {
                self.partition(&mut slot, boundary(-g.gap / 2. - width / 2. + x), true)?;
            }
            if i + 1 < g.count {
                self.partition(&mut slot, boundary(g.gap / 2. + width / 2. + x), false)?;
            }
            let origin = translate(x as f64, 0.);
            let wall = |sign: f64, distance: f64| {
                origin.compose(translate(sign * distance, 0.)).compose(self.plane).compose(rotation([
                    0.,
                    sign * g.flap_angle as f64,
                    sign * g.angle as f64,
                ]))
            };
            for sign in [-1., 1.] {
                lower.volumes.extend(self.partition(&mut slot, wall(sign, shift), false)?);
            }
            let floor = origin.compose(translate(0., -(half - g.depth_tolerance as f64))).compose(self.plane);
            self.partition(&mut slot, floor, true)?;
            let clearance = shift - 0.5 * g.width_tolerance as f64;
            self.partition(&mut slot, wall(-1., clearance), false)?;
            upper.volumes.extend(self.partition(&mut slot, wall(1., clearance), true)?);
        }
        let mut result = if self.as_parts {
            for v in &lower.volumes {
                let mut part = copy_volume(v);
                part.from_upper = false;
                upper.volumes.push(part);
            }
            upper.volumes.extend(source.volumes.iter().filter(|v| !v.is_model_part()).map(copy_volume));
            vec![upper, lower]
        } else {
            for obj in [&mut upper, &mut lower] {
                let inst = source.instances[self.instance].transform;
                let bb = obj.instance_bounding_box(&obj.instances[self.instance], false);
                obj.volumes.extend(
                    source
                        .volumes
                        .iter()
                        .filter(|v| !v.is_model_part() && bb.intersects(bounds(v, inst.compose(v.transform))))
                        .map(copy_volume),
                );
            }
            let inverse = Matrix::from_linear(self.plane.decompose().ok_or("invalid cut plane")?.rotation).inverse();
            let mut objects = self.finish([upper, lower], inverse);
            for obj in &mut objects {
                merge_solids(obj);
            }
            objects
        };
        if self.keep_paint {
            restore(source, instance, &mut result);
        }
        if !progress(g.count + 1, g.count + 1) {
            return Err("cut cancelled");
        }
        Ok(result)
    }
}

// ModelObject::delete_volume folds the last remaining part into every instance.
fn collapse(obj: &mut Object) {
    if let [v] = obj.volumes.as_mut_slice() {
        for inst in &mut obj.instances {
            inst.transform = inst.transform.compose(v.transform);
        }
        v.transform = Matrix::default();
        v.id = orca_model::ObjectId::allocate(14);
    }
}

impl Cut {
    /// Reassign the volumes of a preview. True selects the upper object.
    /// New connectors, if any, follow the selected volumes.
    pub fn perform_by_contour(
        self,
        source: &Object,
        preview: &Object,
        selected: &[bool],
        mut progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<Vec<Object>, &'static str> {
        let instance = source.instances.get(self.instance).ok_or("missing cut instance")?.matrix(true);
        let pose = preview.instances.get(self.instance).ok_or("missing preview instance")?.transform;
        let (parts, joints) = preview.volumes.split_at_checked(selected.len()).ok_or("missing preview part")?;
        let mut upper = empty(preview);
        let mut lower = empty(preview);
        if self.upper.keep && self.lower.keep {
            upper.name.push_str("_A");
            lower.name.push_str("_B");
        }
        for (i, (v, &up)) in parts.iter().zip(selected).enumerate() {
            if !progress(i, parts.len()) {
                return Err("cut cancelled");
            }
            if v.is_model_part() {
                let dst = if up { &mut upper } else { &mut lower };
                dst.volumes.push(copy_volume(v));
            }
        }
        for obj in [&mut upper, &mut lower] {
            let bb = obj.instance_bounding_box(&obj.instances[self.instance], false);
            obj.volumes.extend(
                parts
                    .iter()
                    .filter(|v| !v.is_model_part() && bb.intersects(bounds(v, pose.compose(v.transform))))
                    .map(copy_volume),
            );
        }
        let mut dowels = vec![];
        if !joints.is_empty() {
            if !self.upper.keep || !self.lower.keep {
                return Err("connectors need both sides");
            }
            let mut body = empty(preview);
            body.volumes.extend_from_slice(joints);
            let cut = Cut { connector_start: Some(0), as_parts: false, ..self };
            let mut holes = cut.perform_with_plane(&body, |_, _| true)?.into_iter();
            for obj in [&mut upper, &mut lower] {
                obj.volumes.extend(holes.next().ok_or("connector misses plane")?.volumes);
            }
            dowels.extend(holes);
        }
        let inverse = Matrix::from_linear(self.plane.decompose().ok_or("invalid cut plane")?.rotation).inverse();
        let mut objects = self.finish([upper, lower], inverse);
        for obj in &mut objects {
            merge_solids(obj);
        }
        if self.keep_paint {
            restore(source, instance, &mut objects);
        }
        objects.extend(dowels);
        if !progress(parts.len(), parts.len()) {
            return Err("cut cancelled");
        }
        Ok(objects)
    }
}

/// GLGizmoCut3D::get_connector_mesh and apply_cut_connectors.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(i32)]
pub enum ConnectorKind {
    Plug,
    Dowel,
    Snap,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConnectorStyle {
    Prism,
    Frustum,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConnectorShape {
    Triangle,
    Square,
    Hexagon,
    Circle,
}
#[derive(Debug, Clone, Copy)]
pub struct Connector {
    pub kind: ConnectorKind,
    pub style: ConnectorStyle,
    pub shape: ConnectorShape,
    pub position: [f64; 3],
    pub rotation: Matrix,
    pub radius: f32,
    pub height: f32,
    pub radius_tolerance: f32,
    pub height_tolerance: f32,
    pub z_angle: f32,
}
impl Connector {
    /// Of radius and height 1.
    pub fn mesh(self, space: f32, bulge: f32) -> Mesh {
        let sectors = match self.shape {
            ConnectorShape::Triangle => 3,
            ConnectorShape::Square => 4,
            ConnectorShape::Hexagon => 6,
            ConnectorShape::Circle => 360,
        };
        let step = 2. * PI / sectors as f64;
        match (self.kind, self.style) {
            (ConnectorKind::Snap, _) => orca_mesh::its_make_snap(1., 1., space, bulge),
            (_, ConnectorStyle::Prism) => orca_mesh::its_make_cylinder(1., 1., step),
            (ConnectorKind::Plug, _) => orca_mesh::its_make_frustum(1., 1., step),
            (ConnectorKind::Dowel, _) => orca_mesh::its_make_frustum_dowel(1., 1., sectors),
        }
    }
}
/// Append centered negative volumes at their final positions. Pass the
/// returned start index to Cut::connector_start when cutting by plane.
pub fn apply_cut_connectors(
    obj: &mut Object,
    connectors: &[Connector],
    name: &str,
    snap_space: f32,
    snap_bulge: f32,
    mut progress: impl FnMut(usize, usize) -> bool,
) -> Result<usize, &'static str> {
    let start = obj.volumes.len();
    if connectors.is_empty() {
        return Ok(start);
    }
    let mut prepared = Object::default();
    let mut number = obj.cut_id.as_ref().map_or(0, |id| id.connectors_cnt);
    for (i, c) in connectors.iter().enumerate() {
        if !progress(i, connectors.len()) {
            return Err("connectors cancelled");
        }
        if !(c.height > 0. && c.radius > 0. && c.height.is_finite() && c.radius.is_finite())
            || (c.kind == ConnectorKind::Snap
                && (!(0.0..=0.5).contains(&snap_space) || !snap_bulge.is_finite() || snap_bulge < 0.))
        {
            return Err("invalid connector dimensions");
        }
        let v = prepared.add_volume(c.mesh(snap_space, snap_bulge), Kind::NegativeVolume);
        let mut translation = Matrix::default();
        translation.set_offset(c.position);
        let scale =
            Matrix::from_linear([[c.radius as f64, 0., 0.], [0., c.radius as f64, 0.], [0., 0., c.height as f64]]);
        v.transform = translation.compose(c.rotation).compose(rotation([0., 0., -f64::from(c.z_angle)])).compose(scale);
        v.cut_info = Some(orca_model::CutInfo {
            connector_type: c.kind as i32,
            radius_tolerance: c.radius_tolerance,
            height_tolerance: c.height_tolerance,
        });
        number = number.checked_add(1).ok_or("connector count overflow")?;
        v.name = format!("{name}-{number}");
    }
    if !progress(connectors.len(), connectors.len()) {
        return Err("connectors cancelled");
    }
    obj.volumes.append(&mut prepared.volumes);
    obj.cut_id
        .get_or_insert_with(|| orca_model::CutId {
            id: orca_model::ObjectId::allocate(1).0,
            check_sum: 1,
            connectors_cnt: 0,
        })
        .connectors_cnt = number;
    Ok(start)
}

/// Plane coordinates relative to the selected instance's translation.
pub fn cut_contours(obj: &Object, instance: usize, plane: Matrix) -> Vec<orca_geometry::ExPolygon> {
    use orca_mesh::slicer::{MeshSlicingParams, MeshSlicingParamsEx, slice_mesh_ex};
    let Some(instance) = obj.instances.get(instance) else { return vec![] };
    let local = plane.inverse().compose(instance.matrix(true));
    let (mut solid, mut negative) = (vec![], vec![]);
    for v in &obj.volumes {
        let dst = match v.kind {
            Kind::ModelPart => &mut solid,
            Kind::NegativeVolume => &mut negative,
            _ => continue,
        };
        let params = MeshSlicingParamsEx {
            base: MeshSlicingParams { trafo: local.compose(v.transform), ..Default::default() },
            ..Default::default()
        };
        let layer = slice_mesh_ex(&v.mesh, &[0.], params).remove(0);
        *dst = orca_geometry::union_ex_pair(dst, &layer);
    }
    orca_geometry::diff_ex(&solid, &negative)
}

impl Connector {
    /// Before extrusion, position is the base in plane coordinates and height
    /// is the visible depth. GLGizmoCut checks the unit mesh's transformed box.
    pub fn placement_bounds(self, plane: Matrix, space: f32, bulge: f32) -> BoundingBoxf3 {
        let (min, max) = self.mesh(space, bulge).bounds();
        let scale = [self.radius.into(), self.radius.into(), self.height.into()];
        let transform = assemble_transform(self.position, [0.; 3], scale, [1.; 3]);
        BoundingBoxf3::new(min.map(f64::from), max.map(f64::from)).transformed(plane.compose(transform))
    }
}
