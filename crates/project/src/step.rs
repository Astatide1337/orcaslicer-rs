//! Format/STEP.cpp geometry for inspection. OpenCASCADE and stepmesh use different tessellators.
use super::*;
use stepmesh::p21::{Exchange, Record, Value as Param};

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
        Param::Int(n) => Ok(*n as f64),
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
fn single<'a>(x: &'a Exchange, name: &str) -> Result<&'a Record> {
    let mut records = x.entities.values().flat_map(|e| &e.records).filter(|r| r.name == name);
    let r = records.next().ok_or_else(bad)?;
    if records.next().is_some() {
        return Err(bad());
    }
    Ok(r)
}
fn truth(p: &Param) -> bool {
    matches!(p, Param::Enum(s) if s == "T")
}
fn finite(p: [f64; 3]) -> Result<[f32; 3]> {
    let p = p.map(|v| v as f32);
    if p.iter().all(|v| v.is_finite()) { Ok(p) } else { Err(bad()) }
}
/// Single-product millimetre files with triangular POLY_LOOP faces or
/// rectangular plane trims have no curved edges to discretize.
fn planar(data: &[u8]) -> Result<(String, IndexedTriangleSet)> {
    let x = stepmesh::p21::parse(data).map_err(|_| bad())?;
    single(&x, "LENGTH_UNIT")?;
    let millimetres = x.entities.values().any(|e| {
        e.records.iter().any(|r| r.name == "LENGTH_UNIT")
            && e.records.iter().any(|r| {
                r.name == "SI_UNIT"
                    && matches!(r.params.as_slice(), [Param::Enum(a), Param::Enum(b)] if a == "MILLI" && b == "METRE")
            })
    });
    if !millimetres {
        return Err(bad());
    }
    let Some(Param::Str(name)) = single(&x, "PRODUCT")?.params.get(1) else {
        return Err(bad());
    };
    let mut vertices = Vec::new();
    let mut faces = Vec::new();
    if let Ok(brep) = single(&x, "FACETED_BREP") {
        let [_, shell] = brep.params.as_slice() else {
            return Err(bad());
        };
        let [_, Param::List(items)] = record(&x, shell, "CLOSED_SHELL")? else {
            return Err(bad());
        };
        if items.len() > 2_000_000 {
            return Err(bad());
        }
        for item in items {
            let [_, Param::List(bounds), surface, sense] = record(&x, item, "FACE_SURFACE")? else {
                return Err(bad());
            };
            let [bound] = bounds.as_slice() else {
                return Err(bad());
            };
            let [_, poly, orientation] = record(&x, bound, "FACE_OUTER_BOUND")? else {
                return Err(bad());
            };
            record(&x, surface, "PLANE")?;
            if !truth(sense) || !truth(orientation) {
                return Err(bad());
            }
            let [_, Param::List(points)] = record(&x, poly, "POLY_LOOP")? else {
                return Err(bad());
            };
            let [a, b, c] = points.as_slice() else {
                return Err(bad());
            };
            let i = vertices.len();
            for p in [c, a, b] {
                vertices.push(finite(point(&x, p, "CARTESIAN_POINT")?)?)
            }
            faces.push([i, i + 1, i + 2])
        }
    } else {
        let [_, Param::List(items)] = single(&x, "GEOMETRIC_SET")?.params.as_slice() else {
            return Err(bad());
        };
        if items.len() > 1_000_000 {
            return Err(bad());
        }
        for item in items {
            let [_, plane, u0, u1, v0, v1, s, t] = record(&x, item, "RECTANGULAR_TRIMMED_SURFACE")? else {
                return Err(bad());
            };
            if !truth(s) || !truth(t) {
                return Err(bad());
            }
            let [_, axis] = record(&x, plane, "PLANE")? else {
                return Err(bad());
            };
            let [_, origin, z, xdir] = record(&x, axis, "AXIS2_PLACEMENT_3D")? else {
                return Err(bad());
            };
            let o = point(&x, origin, "CARTESIAN_POINT")?;
            let [a, b, c] = point(&x, z, "DIRECTION")?;
            let d @ [l, m, n] = point(&x, xdir, "DIRECTION")?;
            let e = [b * n - c * m, c * l - a * n, a * m - b * l];
            if (d.iter().map(|v| v * v).sum::<f64>() - 1.).abs() > 1e-10
                || (e.iter().map(|v| v * v).sum::<f64>() - 1.).abs() > 1e-10
            {
                return Err(bad());
            }
            let i = vertices.len();
            for (u, v) in [(u1, v1), (u0, v1), (u0, v0), (u1, v0)] {
                let (u, v) = (number(u)?, number(v)?);
                vertices.push(finite(std::array::from_fn(|k| o[k] + u * d[k] + v * e[k]))?)
            }
            faces.extend([[i, i + 1, i + 2], [i, i + 2, i + 3]]);
        }
    }
    let mut mesh = IndexedTriangleSet::new(vertices, faces).map_err(|_| bad())?;
    mesh.merge_vertices();
    mesh.remove_degenerate_faces();
    mesh.compactify_vertices();
    Ok((name.clone(), mesh))
}
pub fn load_step(path: &Path) -> Result<Model> {
    let mut data = Vec::new();
    std::fs::File::open(path)?.take((16 << 20) + 1).read_to_end(&mut data)?;
    if data.len() > 16 << 20 {
        return Err(bad());
    }
    let options = stepmesh::Options { max_triangles: Some(2_000_000), ..Default::default() };
    let mut model = Model::default();
    let obj = model.add_object();
    obj.name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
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
    match stepmesh::read_step(&data, &options) {
        Ok(m) => {
            for solid in m.solids {
                let vertices = solid.positions.into_iter().map(finite).collect::<Result<Vec<_>>>()?;
                let faces = solid.triangles.into_iter().map(|f| f.map(|i| i as usize)).collect();
                add(solid.name.unwrap_or_default(), IndexedTriangleSet::new(vertices, faces).map_err(|_| bad())?)?
            }
        }
        Err(_) => {
            let (name, mesh) = planar(&data)?;
            add(name, mesh)?
        }
    }
    if obj.volumes.is_empty() {
        return Err(bad());
    }
    Ok(model)
}
