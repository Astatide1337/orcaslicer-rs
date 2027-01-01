//! STEP product transfer and OCCT planar meshing.
use super::*;
mod p21;
mod round;
mod spline;
use p21::{Exchange, Value as Param};

fn record<'a>(x: &'a Exchange, p: &Param, name: &str) -> Result<&'a [Param]> {
    let Param::Ref(id) = p else { return Err(bad()) };
    x.entities
        .get(id)
        .and_then(|e| e.records.iter().find(|r| r.name == name))
        .map(|r| r.params.as_slice())
        .ok_or_else(bad)
}
fn number(v: &Param) -> Result<f64> {
    match v {
        Param::Real(n) => Ok(*n),
        _ => Err(bad()),
    }
}
fn point(x: &Exchange, p: &Param, name: &str) -> Result<[f64; 3]> {
    let [_, Param::List(coords)] = record(x, p, name)? else {
        return Err(bad());
    };
    let [a, b, c] = coords.as_slice() else {
        return Err(bad());
    };
    Ok([number(a)?, number(b)?, number(c)?])
}
fn truth(p: &Param) -> bool {
    matches!(p, Param::Enum(s) if s == "T")
}
fn finite(p: [f64; 3]) -> Result<[f32; 3]> {
    let p = p.map(|v| v as f32);
    if p.iter().all(|v| v.is_finite()) { Ok(p) } else { Err(bad()) }
}
type V = [f64; 3];
fn cross([a, b, c]: V, [d, e, f]: V) -> V {
    [b * f - c * e, c * d - a * f, a * e - b * d]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(v: V) -> Result<V> {
    let d = dot(v, v).sqrt();
    if d < 1e-15 || !d.is_finite() {
        return Err(bad());
    }
    Ok(v.map(|x| x / d))
}
struct Plane {
    origin: V,
    u: V,
    v: V,
}
impl Plane {
    fn read(x: &Exchange, p: &Param, scale: f64) -> Result<Self> {
        let [_, axis] = record(x, p, "PLANE")? else { return Err(bad()) };
        Self::frame(x, axis, scale)
    }
    fn frame(x: &Exchange, axis: &Param, scale: f64) -> Result<Self> {
        let [_, o, z, d] = record(x, axis, "AXIS2_PLACEMENT_3D")? else { return Err(bad()) };
        let origin = point(x, o, "CARTESIAN_POINT")?.map(|k| k * scale);
        let normal = unit(point(x, z, "DIRECTION")?)?;
        // gp_Ax2(P,V) chooses a perpendicular with the smallest component zero.
        let reference = if matches!(d, Param::Other) {
            let [a, b, c] = normal;
            let [l, m, n] = normal.map(f64::abs);
            if m <= l && m <= n {
                if l > n { [-c, 0., a] } else { [c, 0., -a] }
            } else if l <= m && l <= n {
                if m > n { [0., -c, b] } else { [0., c, -b] }
            } else if l > m {
                [-b, a, 0.]
            } else {
                [b, -a, 0.]
            }
        } else {
            point(x, d, "DIRECTION")?
        };
        let v = unit(cross(normal, unit(reference)?))?;
        let u = unit(cross(v, normal))?;
        Ok(Self { origin, u, v })
    }
    fn eval(&self, [a, b]: [f64; 2]) -> V {
        std::array::from_fn(|i| self.origin[i] + a * self.u[i] + b * self.v[i])
    }
    fn uv(&self, p: V) -> [f64; 2] {
        let d = std::array::from_fn(|i| p[i] - self.origin[i]);
        [dot(d, self.u), dot(d, self.v)]
    }
}
fn id(p: &Param) -> Result<u64> {
    if let Param::Ref(i) = p { Ok(*i) } else { Err(bad()) }
}
fn either<'a>(x: &'a Exchange, p: &Param, names: &[&str]) -> Result<&'a [Param]> {
    let e = x.entities.get(&id(p)?).ok_or_else(bad)?;
    e.records.iter().find(|r| names.contains(&r.name.as_str())).map(|r| r.params.as_slice()).ok_or_else(|| {
        Error::new(
            io::ErrorKind::Unsupported,
            format!("Unsupported STEP entity {}", e.records.first().map_or("unknown", |r| r.name.as_str())),
        )
    })
}
// XCAF locations compose from the parent to the referred shape. Keep the
// placement in double precision until the STL facet is emitted.
#[derive(Clone, Copy)]
struct Placement {
    axes: [V; 3],
    origin: V,
}
impl Placement {
    const ID: Self = Self { axes: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]], origin: [0.; 3] };
    fn apply(self, p: V) -> V {
        std::array::from_fn(|i| self.origin[i] + dot(self.axes[i], p))
    }
    fn between(from: Plane, to: Plane) -> Self {
        let a = [from.u, from.v, cross(from.u, from.v)];
        let b = [to.u, to.v, cross(to.u, to.v)];
        let axes = std::array::from_fn(|i| std::array::from_fn(|j| dot(b.map(|v| v[i]), a.map(|v| v[j]))));
        let origin = std::array::from_fn(|i| to.origin[i] - dot(axes[i], from.origin));
        Self { axes, origin }
    }
    fn compose(self, child: Self) -> Self {
        let axes = self.axes.map(|row| std::array::from_fn(|j| dot(row, child.axes.map(|v| v[j]))));
        Self { axes, origin: self.apply(child.origin) }
    }
}
fn transfer(
    x: &Exchange,
    solids: &[&Param],
    deflection: orca_occt::Deflection,
    scale: f64,
    location: Placement,
    budget: &mut usize,
) -> Result<IndexedTriangleSet> {
    let mut vertices = Vec::new();
    let mut faces = Vec::new();
    let mut shared = std::collections::HashMap::new();
    let mut items = vec![];
    for &solid in solids {
        let group =
            if let Ok([_, Param::List(items)]) = either(x, solid, &["GEOMETRIC_SET", "OPEN_SHELL", "CLOSED_SHELL"]) {
                items
            } else {
                let [_, shell] = either(x, solid, &["FACETED_BREP", "MANIFOLD_SOLID_BREP"])? else { return Err(bad()) };
                let [_, Param::List(items)] = either(x, shell, &["CLOSED_SHELL"])? else { return Err(bad()) };
                items
            };
        if items.len() + group.len() > 100000 {
            return Err(bad());
        }
        items.extend(group);
    }
    let mut emit = |nodes: Vec<V>, triangles: Vec<[usize; 3]>, reverse: bool| -> Result<()> {
        *budget = budget.checked_sub(nodes.len()).ok_or_else(bad)?;
        for mut f in triangles {
            if reverse {
                f.swap(1, 2);
            }
            let i = vertices.len();
            for k in f {
                vertices.push(finite(location.apply(nodes[k]))?);
            }
            faces.push([i, i + 1, i + 2]);
        }
        Ok(())
    };
    for item in items {
        let mut nodes = vec![];
        let mut wire = vec![];
        let plane;
        let reverse;
        let uv: Vec<_>;
        if let Ok([_, s, a, b, c, d, t1, t2]) = record(x, item, "RECTANGULAR_TRIMMED_SURFACE") {
            if !truth(t1) || !truth(t2) {
                return Err(bad());
            }
            plane = Plane::read(x, s, scale)?;
            reverse = false;
            uv = vec![
                [number(a)?, number(c)?],
                [number(a)?, number(d)?],
                [number(b)?, number(c)?],
                [number(b)?, number(d)?],
            ]
            .into_iter()
            .map(|p| p.map(|k| k * scale))
            .collect();
            nodes.extend(uv.iter().map(|&p| plane.eval(p)));
            wire.extend([1, 0, 2, 3]);
        } else {
            let [_, Param::List(bounds), s, sense] = either(x, item, &["FACE_SURFACE", "ADVANCED_FACE"])? else {
                return Err(bad());
            };

            reverse = !truth(sense);
            let [bound] = bounds.as_slice() else { return Err(bad()) };
            let [_, boundary, ori] = either(x, bound, &["FACE_BOUND", "FACE_OUTER_BOUND"])? else { return Err(bad()) };
            if let Ok([_, vertex]) = record(x, boundary, "VERTEX_LOOP") {
                let [_, point_ref] = record(x, vertex, "VERTEX_POINT")? else { return Err(bad()) };
                let pole = point(x, point_ref, "CARTESIAN_POINT")?.map(|v| v * scale);
                let (p, f) = round::sphere(x, s, scale, pole, deflection)?;
                emit(p, f, reverse)?;
                continue;
            }
            let [_, Param::List(edges)] = either(x, boundary, &["EDGE_LOOP", "POLY_LOOP"])? else { return Err(bad()) };
            if record(x, s, "B_SPLINE_SURFACE_WITH_KNOTS").is_ok() {
                let (p, f) = spline::patch(x, s, edges, scale, deflection)?;
                emit(p, f, reverse)?;
                continue;
            }
            if record(x, s, "TOROIDAL_SURFACE").is_ok() {
                let (p, f) = round::torus(x, s, edges, scale, deflection)?;
                emit(p, f, reverse)?;
                continue;
            }
            if record(x, s, "CONICAL_SURFACE").is_ok() {
                let (p, f) = round::cone(x, s, edges, scale, deflection)?;
                emit(p, f, reverse)?;
                continue;
            }
            if record(x, s, "CYLINDRICAL_SURFACE").is_ok() {
                let (p, f) = round::cylinder(x, s, edges, scale, deflection)?;
                emit(p, f, reverse)?;
                continue;
            }
            either(x, s, &["PLANE"])?;
            plane = Plane::read(x, s, scale)?;
            if let [edge] = edges.as_slice() {
                let (p, f) = round::disk(x, edge, scale, &plane, deflection)?;
                emit(p, f, reverse)?;
                continue;
            }
            if !(3..=4096).contains(&edges.len()) {
                return Err(bad());
            }
            let poly = record(x, boundary, "POLY_LOOP").is_ok();
            let mut ids = std::collections::HashMap::new();
            let mut ends = vec![];
            for (i, edge) in edges.iter().enumerate() {
                let (a, b, forward) = if poly {
                    let (a, b) = (id(edge)?, id(&edges[(i + 1) % edges.len()])?);
                    let &(u, v) = &*shared.entry((a.min(b), a.max(b))).or_insert((a, b));
                    (u, v, u == a)
                } else {
                    let [_, _, _, curve, dir] = record(x, edge, "ORIENTED_EDGE")? else { return Err(bad()) };
                    let [_, first, last, geom, _] = record(x, curve, "EDGE_CURVE")? else { return Err(bad()) };
                    let line = record(x, geom, "SURFACE_CURVE").ok().and_then(|p| p.get(1)).unwrap_or(geom);
                    either(x, line, &["LINE"])?;
                    (id(first)?, id(last)?, truth(dir))
                };
                for k in [a, b] {
                    if let std::collections::hash_map::Entry::Vacant(entry) = ids.entry(k) {
                        let r = Param::Ref(k);
                        let pt = if poly { &r } else { record(x, &r, "VERTEX_POINT")?.get(1).ok_or_else(bad)? };
                        entry.insert(nodes.len());
                        nodes.push(point(x, pt, "CARTESIAN_POINT")?.map(|v| v * scale));
                    }
                }
                let (start, end) = if forward { (a, b) } else { (b, a) };
                wire.push(ids[&start]);
                ends.push(ids[&end]);
            }
            if !ends.iter().eq(wire.iter().cycle().skip(1).take(wire.len())) {
                return Err(bad());
            }
            if truth(ori) != truth(sense) {
                wire.reverse();
            }
            uv = nodes.iter().map(|&p| plane.uv(p)).collect();
        }

        let (_, triangles) = orca_occt::surface_face(&uv, &wire, orca_occt::Surface::Plane, deflection, |p| {
            location.apply(plane.eval(p))
        })
        .ok_or_else(bad)?;
        emit(nodes, triangles, reverse)?;
    }
    Ok(IndexedTriangleSet::new(vertices, faces).map_err(|_| bad())?.repair_stl_facets())
}
fn transfer_products(data: &[u8], options: StepOptions) -> Result<Vec<(String, IndexedTriangleSet)>> {
    let x = p21::parse(data)?;
    let mut scale = None;
    let mut volumes = vec![];
    let mut budget = MANY;
    for e in x.entities.values().filter(|e| e.records.iter().any(|r| r.name == "LENGTH_UNIT")) {
        let r = e.records.iter().find(|r| r.name == "SI_UNIT").ok_or_else(bad)?;
        let [prefix, Param::Enum(unit)] = r.params.as_slice() else { return Err(bad()) };
        if unit != "METRE" {
            return Err(bad());
        }
        let value = match prefix {
            Param::Enum(p) if p == "MILLI" => 1.,
            Param::Enum(p) if p == "CENTI" => 10.,
            Param::Other => 1000.,
            _ => return Err(bad()),
        };
        if scale.replace(value).is_some_and(|v| v != value) {
            return Err(bad());
        }
    }
    let scale = scale.ok_or_else(bad)?;
    let mut graph = std::collections::BTreeMap::<u64, Vec<(u64, Placement)>>::new();
    let mut children = std::collections::BTreeSet::new();
    for r in x.entities.values().flat_map(|e| &e.records).filter(|r| r.name == "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION")
    {
        let [rel, _] = r.params.as_slice() else { return Err(bad()) };
        let [_, _, from, to] = record(&x, rel, "REPRESENTATION_RELATIONSHIP")? else { return Err(bad()) };
        let [op] = either(&x, rel, &["REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION"])? else { return Err(bad()) };
        let [_, _, source, dest] = either(&x, op, &["ITEM_DEFINED_TRANSFORMATION"])? else { return Err(bad()) };
        let source = Plane::frame(&x, source, scale)?;
        let dest = Plane::frame(&x, dest, scale)?;
        let transform = Placement::between(source, dest);
        graph.entry(id(to)?).or_default().push((id(from)?, transform));
        children.insert(id(from)?);
    }
    let mut roots = vec![];
    let mut labels = std::collections::BTreeMap::new();
    for link in x.entities.values().flat_map(|e| &e.records).filter(|r| r.name == "SHAPE_DEFINITION_REPRESENTATION") {
        let [def, repr] = link.params.as_slice() else { return Err(bad()) };
        let [_, _, product] = record(&x, def, "PRODUCT_DEFINITION_SHAPE")? else { return Err(bad()) };
        let [_, _, formation, _] = record(&x, product, "PRODUCT_DEFINITION")? else { return Err(bad()) };
        let product = either(
            &x,
            formation,
            &["PRODUCT_DEFINITION_FORMATION", "PRODUCT_DEFINITION_FORMATION_WITH_SPECIFIED_SOURCE"],
        )?
        .get(2)
        .ok_or_else(bad)?;
        let Some(Param::Str(name)) = record(&x, product, "PRODUCT")?.get(1) else { return Err(bad()) };
        let k = id(repr)?;
        if labels.insert(k, name).is_some() {
            return Err(bad());
        }
        if !children.contains(&k) {
            roots.push((k, Placement::ID, 0));
        }
    }
    roots.reverse();
    let mut remaining = MANY;
    let mut visited = std::collections::BTreeSet::new();
    while let Some((k, location, depth)) = roots.pop() {
        remaining = remaining.checked_sub(1).ok_or_else(bad)?;
        if depth > 64 {
            return Err(bad());
        }
        visited.insert(k);
        let name = *labels.get(&k).ok_or_else(bad)?;
        if let Some(components) = graph.get(&k) {
            if components.len() + roots.len() > remaining {
                return Err(bad());
            }
            roots.extend(components.iter().rev().map(|&(child, t)| (child, location.compose(t), depth + 1)));
            continue;
        }
        let repr = &Param::Ref(k);
        let [_, Param::List(items), _] = either(
            &x,
            repr,
            &[
                "GEOMETRICALLY_BOUNDED_SURFACE_SHAPE_REPRESENTATION",
                "FACETED_BREP_SHAPE_REPRESENTATION",
                "ADVANCED_BREP_SHAPE_REPRESENTATION",
                "MANIFOLD_SURFACE_SHAPE_REPRESENTATION",
                "SHAPE_REPRESENTATION",
            ],
        )?
        else {
            return Err(bad());
        };
        let mut solids = vec![];
        let mut shells = vec![];
        let mut loose = vec![];
        let mut all = vec![];
        for item in items {
            if record(&x, item, "AXIS2_PLACEMENT_3D").is_ok() {
                continue;
            }
            if let Ok([_, Param::List(group)]) = record(&x, item, "SHELL_BASED_SURFACE_MODEL") {
                if group.len() + all.len() > 4096 {
                    return Err(bad());
                }
                shells.extend(group);
                all.extend(group);
            } else {
                if record(&x, item, "GEOMETRIC_SET").is_ok() {
                    loose.push(item);
                } else {
                    solids.push(item);
                }
                all.push(item);
            }
        }
        let mut add = |label: String, parts: &[&Param]| -> Result<()> {
            if label.len() > 4096 || volumes.len() >= 4096 {
                return Err(bad());
            }
            volumes.push((label, transfer(&x, parts, options.deflection, scale, location, &mut budget)?));
            Ok(())
        };
        if name.len() > 4096 || all.is_empty() {
            return Err(bad());
        }
        if options.split_compound && all.len() > 1 {
            for (kind, parts) in [("SOLID", solids), ("SHELL", shells)] {
                for (index, part) in parts.into_iter().enumerate() {
                    add(format!("{name}-{kind}-{}", index + 1), &[part])?;
                }
            }
            if !loose.is_empty() {
                add(name.clone(), &loose)?;
            }
        } else {
            add(name.clone(), &all)?;
        }
    }
    if volumes.is_empty() || visited.len() != labels.len() {
        return Err(bad());
    }
    Ok(volumes)
}
#[derive(Clone, Copy)]
pub struct StepOptions {
    pub deflection: orca_occt::Deflection,
    pub split_compound: bool,
}
impl Default for StepOptions {
    fn default() -> Self {
        Self { deflection: orca_occt::STEP, split_compound: false }
    }
}
/// The original's mesh where the port covers the file, otherwise one of the
/// same fineness.
pub fn load_step_with_options(path: &Path, options: StepOptions) -> Result<Model> {
    read_step(path, options, true)
}
pub fn load_step(path: &Path) -> Result<Model> {
    read_step(path, StepOptions::default(), true)
}
/// An error for a file that the port does not cover yet
pub fn load_step_exact(path: &Path, options: StepOptions) -> Result<Model> {
    read_step(path, options, false)
}
fn read_step(path: &Path, options: StepOptions, any: bool) -> Result<Model> {
    let d = options.deflection;
    if ![d.chord, d.angle].into_iter().all(|v| v.is_finite() && v > 1e-7) {
        return Err(bad());
    }
    let mut data = Vec::new();
    std::fs::File::open(path)?.take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err(bad());
    }
    let mut model = Model::default();
    let obj = model.add_object();
    obj.name = crate::mesh::object_name(path);
    obj.input_file = path.to_string_lossy().into_owned();
    let mut add = |name: String, mesh: IndexedTriangleSet| -> Result<()> {
        if mesh.indices().is_empty() {
            return Err(bad());
        }
        let n = obj.volumes.len();
        let input = obj.input_file.clone();
        let v = obj.add_volume(mesh, Kind::ModelPart);
        v.name = name;
        v.source.input_file = input;
        v.source.object_idx = Some(0);
        v.source.volume_idx = Some(n);
        Ok(())
    };
    match transfer_products(&data, options) {
        Ok(parts) => {
            for (name, mesh) in parts {
                add(name, mesh)?;
            }
        }
        Err(e) if !any => return Err(e),
        Err(_) => {
            let options = stepmesh::Options {
                linear_deflection: d.chord,
                angular_deflection: d.angle,
                max_triangles: Some(MANY),
                // Faces of other programs can miss their edges by some.
                max_boundary_gap: Some(0.5),
            };
            let m = stepmesh::read_step(&data, &options)
                .map_err(|e| Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
            for solid in m.solids {
                let vertices = solid.positions.into_iter().map(finite).collect::<Result<Vec<_>>>()?;
                let faces = solid.triangles.into_iter().map(|f| f.map(|i| i as usize)).collect();
                add(solid.name.unwrap_or_default(), IndexedTriangleSet::new(vertices, faces).map_err(|_| bad())?)?
            }
        }
    }
    if obj.volumes.is_empty() {
        return Err(bad());
    }
    Ok(model)
}
