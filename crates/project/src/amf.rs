//! Format/AMF.cpp
use super::*;
use orca_geometry::assemble_transform;
pub fn load_amf(path: &Path) -> Result<(Project, bool)> {
    let mut f = std::fs::File::open(path)?;
    if !f.metadata()?.is_file() || f.metadata()?.len() > LIMIT {
        return Err(bad());
    }
    let mut prefix = [0; 2];
    f.read_exact(&mut prefix)?;
    let data = if &prefix == b"PK" {
        read_parts(path, |n| n.to_ascii_lowercase().ends_with(".amf"))?.into_values().next().ok_or_else(bad)?
    } else {
        let mut bytes = prefix.to_vec();
        f.take(LIMIT - 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(bad());
        }
        bytes
    };
    let text = std::str::from_utf8(&data).map_err(|_| bad())?;
    if !bounded_entities(text) {
        return Err(bad());
    }
    // AMF files may declare their own entities.
    let options = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: 4_000_000 };
    let doc = Document::parse_with_options(text, options).map_err(|_| bad())?;
    let root = doc.root_element();
    if root.tag_name().name() != "amf" {
        return Err(bad());
    }
    let mut p = Project::default();
    let mut ids = BTreeMap::new();
    let mut budget = 8_000_000usize;
    for material in children(root, "material") {
        let m = p.model.add_material(material.attribute("id").unwrap_or("_"));
        for a in children(material, "metadata") {
            m.attributes.insert(a.attribute("type").ok_or_else(bad)?.into(), a.text().unwrap_or_default().into());
        }
    }
    for n in children(root, "object") {
        let index = p.model.objects.len();
        ids.insert(n.attribute("id").ok_or_else(bad)?, index);
        let o = p.model.add_object();
        o.name = name(n)?;
        for mesh in children(n, "mesh") {
            let mut vertices = vec![];
            for v in children(mesh, "vertices").flat_map(|v| children(v, "vertex")) {
                let c = children(v, "coordinates").next().ok_or_else(bad)?;
                vertices.push(["x", "y", "z"].map(|k| value(c, k, 0.)));
            }
            for part in children(mesh, "volume") {
                budget = budget.checked_sub(vertices.len()).ok_or_else(bad)?;
                let mut used = vec![usize::MAX; vertices.len()];
                let mut faces = vec![];
                for tri in children(part, "triangle") {
                    let mut face = [0; 3];
                    for (i, key) in ["v1", "v2", "v3"].iter().enumerate() {
                        face[i] = children(tri, key)
                            .next()
                            .and_then(|n| n.text())
                            .and_then(|s| s.trim().parse().ok())
                            .ok_or_else(bad)?;
                        *used.get_mut(face[i]).ok_or_else(bad)? = 0;
                    }
                    faces.push(face);
                }
                if faces.is_empty() {
                    return Err(bad());
                }
                let mut points = vec![];
                for (u, &v) in used.iter_mut().zip(&vertices) {
                    if *u == 0 {
                        *u = points.len();
                        points.push(v)
                    }
                }
                for i in faces.iter_mut().flatten() {
                    *i = used[*i]
                }
                let mut its = IndexedTriangleSet::new(points, faces).map_err(|_| bad())?;
                if its.volume() < 0. {
                    its.flip_triangles()
                }
                let j = o.volumes.len();
                let v = o.add_volume(its, Kind::ModelPart);
                v.source.input_file = path.to_string_lossy().into_owned();
                v.source.object_idx = Some(index);
                v.source.volume_idx = Some(j);
                v.name = name(part)?;
            }
        }
    }
    let mut placements = BTreeMap::new();
    for n in children(root, "constellation").flat_map(|c| children(c, "instance")) {
        if let Some(&idx) = ids.get(attr(n, "objectid"))
            && n.children().any(|n| n.is_element())
        {
            let vec3 = |keys: [&'static str; 3], d| keys.map(|k| value(n, k, d) as f64);
            let t = assemble_transform(
                vec3(["deltax", "deltay", "deltaz"], 0.),
                vec3(["rx", "ry", "rz"], 0.),
                vec3(["scalex", "scaley", "scalez"], value(n, "scale", 1.)),
                vec3(["mirrorx", "mirrory", "mirrorz"], 1.),
            );
            placements.entry(attr(n, "objectid")).or_insert_with(Vec::new).push((
                idx,
                t,
                value(n, "printable", 1.) != 0.,
            ));
        }
    }
    // AMF constellations create a separate model object after the first placement.
    for group in placements.into_values() {
        for (i, (idx, t, printable)) in group.into_iter().enumerate() {
            let target = if i == 0 {
                idx
            } else {
                let source = &p.model.objects[idx];
                budget = budget
                    .checked_sub(
                        source.name.len()
                            + source
                                .volumes
                                .iter()
                                .map(|v| 128 + v.name.len() + v.source.input_file.len())
                                .sum::<usize>(),
                    )
                    .ok_or_else(bad)?;
                let mut copy = source.clone();
                copy.instances.clear();
                let target = p.model.objects.len();
                let o = p.model.add_object();
                o.name = copy.name;
                o.config.insert("extruder", orca_config::Value::Int(1));
                for mut v in copy.volumes {
                    let new = o.add_volume(IndexedTriangleSet::default(), v.kind);
                    v.id = new.id;
                    *new = v;
                }
                target
            };
            p.model.objects[target].add_instance(t).printable = printable;
        }
    }
    Ok((p, attr(root, "unit") == "inch"))
}
fn value(n: Node<'_, '_>, k: &'static str, d: f32) -> f32 {
    children(n, k).next().and_then(|t| t.text()).and_then(|s| s.trim().parse().ok()).unwrap_or(d)
}
/// The name metadata. Every metadata element of an object or volume needs a type.
fn name(n: Node<'_, '_>) -> Result<String> {
    if children(n, "metadata").any(|m| attribute(m, "type").is_none()) {
        return Err(bad());
    }
    Ok(children(n, "metadata").find(|m| attr(*m, "type") == "name").and_then(|m| m.text()).unwrap_or_default().into())
}
/// Expat's amplification guard: declared entities may not expand past both 8 MiB and 100 times
/// the file. roxmltree bounds only the references made from inside another entity, to 255.
fn bounded_entities(text: &str) -> bool {
    let Some(subset) = text.split_once("<!DOCTYPE").and_then(|(_, dtd)| dtd.rsplit_once("]>")).map(|d| d.0) else {
        return true;
    };
    let nested = if subset.contains('&') { 255 } else { 1 };
    let expanded = text.matches('&').count().saturating_mul(subset.len()).saturating_mul(nested);
    expanded <= (8 << 20).max(text.len().saturating_mul(100))
}
