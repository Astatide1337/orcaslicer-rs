//! Machine-readable model inspection (MeshInspect.cpp and PaintCLI.cpp).
mod numbers;
use crate::report::{Result, unported};
pub use numbers::pretty;
use orca_geometry::{BoundingBoxf3, Scale, Transformation, Vec3d, convex_hull_xy, libstdcxx_sort};
use orca_mesh::{IndexedTriangleSet, its_convex_hull};
use orca_model::{FacetsAnnotation, Model, ModelObject, TriangleSelector};
use serde_json::{Value, json};

fn bbox(b: BoundingBoxf3) -> Value {
    json!({"min":b.min,"max":b.max,"size":b.size()})
}

fn layer(mesh: &IndexedTriangleSet, paint: &FacetsAnnotation, labels: &[&str], count: &mut usize) -> Value {
    if paint.is_empty() {
        return json!({"empty":true});
    }
    let selector = TriangleSelector::new(mesh, paint);
    let mut states = vec![];
    for (i, label) in labels.iter().enumerate() {
        let state = (i + 1) as u8;
        if !selector.has_facets(state) {
            continue;
        }
        let facets = selector.get_facets_strict(state).0;
        let n = facets.indices().len();
        if n == 0 {
            continue;
        }
        *count += n;
        // Strict extraction keeps unreferenced vertices of the original mesh.
        let mut bounds = BoundingBoxf3::default();
        let mut area = 0.;
        for f in 0..n {
            for p in facets.triangle(f) {
                bounds.merge(p.map(f64::from));
            }
            area += f64::from(facets.facet_area(f));
        }
        states.push(json!({"state":label,"facets":n,"area_mm2":area,"bbox":bbox(bounds)}));
    }
    json!({"empty":states.is_empty(),"states":states})
}
pub fn paint(model: &Model, sources: &[String]) -> Value {
    let extruders: Vec<_> = (1..=32).map(|i| format!("extruder_{i}")).collect();
    let names: Vec<_> = extruders.iter().map(String::as_str).collect();
    let mut total = 0;
    let mut painted = 0;
    let mut facets = 0;
    let mut objects = vec![];
    for (i, o) in model.objects.iter().enumerate() {
        let mut volumes = vec![];
        for (j, v) in o.volumes.iter().enumerate() {
            let mut count = 0;
            let labels = &["ENFORCER", "BLOCKER"];
            let paints = json!({
                "supports":layer(&v.mesh,&v.supported_facets,labels,&mut count),
                "seam":layer(&v.mesh,&v.seam_facets,labels,&mut count),
                "mmu_segmentation":layer(&v.mesh,&v.mmu_segmentation_facets,&names,&mut count),
                "fuzzy_skin":layer(&v.mesh,&v.fuzzy_skin_facets,&["FUZZY_SKIN"],&mut count)
            });
            let (lo, hi) = v.mesh.bounds();
            volumes.push(json!({"index":j,"name":v.name,"n_facets":v.mesh.indices().len(),"is_model_part":v.is_model_part(),
                "bbox_mesh_local":bbox(BoundingBoxf3::new(lo.map(f64::from),hi.map(f64::from))),"paints":paints,"painted_facets_total":count}));
            total += 1;
            painted += usize::from(count > 0);
            facets += count;
        }
        objects.push(json!({"index":i,"name":o.name,"volumes":volumes}));
    }
    json!({"sources":sources,"frame":"mesh_local","note":"Coordinates are mesh-local (each volume's own frame). Paint gizmos operate in this frame.",
           "objects":objects,"summary":{"objects":objects.len(),"volumes":total,"volumes_with_paint":painted,"painted_facets_total":facets}})
}

fn sub(a: Vec3d, b: Vec3d) -> Vec3d {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: Vec3d, b: Vec3d) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: Vec3d) -> Vec3d {
    let n = dot(a, a).sqrt();
    a.map(|v| v / n)
}

// Eigen setFromTwoVectors(normal, UnitZ) followed by toRotationMatrix.
fn flatten(n: Vec3d) -> Transformation {
    let [a, b, c] = unit(n);
    if c < -1. + 1e-12 {
        return Transformation::from_linear([[1., 0., 0.], [0., -1., 0.], [0., 0., -1.]]);
    }
    let s = ((1. + c) * 2.).sqrt();
    let x = b * (1. / s);
    let y = -a * (1. / s);
    let w = 0.5 * s;
    Transformation::from_linear([
        [1. - 2. * y * y, 2. * x * y, 2. * y * w],
        [2. * x * y, 1. - 2. * x * x, -2. * x * w],
        [-2. * y * w, 2. * x * w, 1. - (2. * x * x + 2. * y * y)],
    ])
}
#[derive(Clone, Copy)]
struct Plane {
    normal: Vec3d,
    center: Vec3d,
    area: f32,
}

fn plane(normal: Vec3d, mut points: Vec<Vec3d>, inverse: Transformation) -> Option<Plane> {
    let m = inverse.linear();
    let frame = flatten(std::array::from_fn(|i| dot([m[0][i], m[1][i], m[2][i]], normal)));
    for p in &mut points {
        // Point.cpp transforms a dynamic matrix of columns. Eigen reduces
        // the scalar third row from the right after the first two lanes.
        let [x, y, z] = *p;
        let [a, b, c, _] = frame.matrix[2];
        *p = frame.transform_point(*p);
        p[2] = a * x + (b * y + c * z);
    }
    let [x, y, _] = BoundingBoxf3::from_points(&points)?.size();
    let sf = (1. / x.max(y)) as f32 as f64;
    let scale = Transformation::from_linear([[sf, 0., 0.], [0., sf, 0.], [0., 0., 1.]]);
    for p in &mut points {
        *p = scale.transform_point(*p);
    }
    let mut hull = convex_hull_xy(points, Scale::Standard);
    let undo = scale.inverse();
    for p in &mut hull {
        *p = undo.transform_point(*p);
    }
    let mut area = 0f32;
    let mut center = [0.; 3];
    let n = hull.len();
    for (i, &p) in hull.iter().enumerate() {
        let next = hull[(i + 1) % n];
        let prev = hull[(i + n - 1) % n];
        if dot(unit(sub(prev, p)), unit(sub(next, p))) > 1f64.to_radians().cos() {
            return None;
        }
        area = (area as f64 + (p[0] * next[1] - next[0] * p[1])) as f32;
        for k in 0..3 {
            center[k] += p[k];
        }
    }
    let area = area.abs() * 0.5;
    if area < 5. {
        return None;
    }
    let center = inverse.transform_point(frame.inverse().transform_point(center.map(|x| x / n as f64)));
    Some(Plane { normal, center, area })
}

pub type Hulls =
    std::collections::HashMap<String, std::result::Result<IndexedTriangleSet, orca_mesh::HullMergeRequired>>;

fn planes(o: &ModelObject, instance: Transformation, hulls: &Hulls) -> Result<Vec<Plane>> {
    let hull = |m: &IndexedTriangleSet| {
        its_convex_hull(m.vertices()).map_err(|_| unported("Merging complex convex hull facets"))
    };
    let mut parts = IndexedTriangleSet::default();
    for v in o.volumes.iter().filter(|v| v.is_model_part()) {
        let mut part = match hulls.get(&v.source.input_file) {
            Some(h) => h.clone().map_err(|_| unported("Merging complex convex hull facets"))?,
            None => hull(&v.mesh)?,
        };
        part.transform(v.transform, false);
        parts.merge(&part);
    }
    let mesh = hull(&parts)?;
    let neighbors = mesh.face_neighbors();
    let mut seen = vec![false; neighbors.len()];
    let mut faces = vec![];
    for start in 0..seen.len() {
        if seen[start] {
            continue;
        }
        let normal = mesh.face_normal(start);
        let mut stack = vec![start];
        let mut points = vec![];
        while let Some(f) = stack.pop() {
            let other = mesh.face_normal(f);
            if (0..3).any(|i| (normal[i] - other[i]).abs() >= 0.001) {
                continue;
            }
            seen[f] = true;
            points.extend(mesh.triangle(f).map(|p| instance.transform_point(p.map(f64::from))));
            stack.extend(neighbors[f].into_iter().flatten().filter(|&j| !seen[j]));
        }
        if points.len() == 3
            && (0..3).any(|i| {
                let d = sub(points[i], points[(i + 1) % 3]);
                dot(d, d).sqrt() < 1.
            })
        {
            continue;
        }
        faces.push(plane(normal.map(f64::from), points, instance.inverse()));
    }
    // LayOnFace removes rejected faces by swapping with the tail, then sorts reverse iterators.
    let mut i = 0;
    while i < faces.len() {
        if faces[i].is_none() {
            faces.swap_remove(i);
        } else {
            i += 1;
        }
    }
    let mut faces: Vec<_> = faces.into_iter().rev().flatten().collect();
    libstdcxx_sort::sort(&mut faces, |p| p.area.to_bits());
    faces.reverse();
    Ok(faces)
}
pub fn mesh(model: &Model, sources: &[String], hulls: &Hulls) -> Result<Value> {
    let mut objects = vec![];
    for o in &model.objects {
        let count = o.facets_count();
        let mut obj = json!({"name":o.name,"triangle_count":count,"instance_count":o.instances.len(),"bbox_object":bbox(o.raw_mesh_bounding_box())});
        if let Some(inst) = o.instances.first() {
            let faces = planes(o, inst.matrix(true), hulls)?;
            obj["bbox_world"] = bbox(o.instance_bounding_box(inst, false));
            obj["instance_offset"] = json!(inst.transform.offset());
            obj["plane_count"] = json!(faces.len());
            obj["planes"] = Value::Array(
                faces
                    .iter()
                    .take(8)
                    .map(
                        |p| json!({"normal":p.normal,"center":p.center,"area_mm2":(p.area as f64*1000.).round()/1000.}),
                    )
                    .collect(),
            );
        }
        objects.push(obj);
    }
    Ok(
        json!({"objects":objects,"sources":sources,"note":"Lengths in mm. bbox_object and the plane normals and centers are in object coordinates: the parts as currently transformed, without the instance transformation. --ground-face-normal and --ground-face-point take values in these coordinates. area_mm2 uses instance 0's scale, bbox_world is instance 0 on the plate."}),
    )
}

// World bounds in the report are measured after the CLI's default placement.
pub fn place(model: &mut Model, config: &orca_config::DynamicConfig, rotations: bool) -> Result<()> {
    use orca_arrange::{
        ArrangeParams, Bed, apply_arrange_polys, arrange, get_arrange_polys, get_shrink_bedpts, update_arrange_items,
    };
    let mut params = ArrangeParams { allow_rotations: rotations, ..Default::default() };
    let mut items =
        get_arrange_polys(model, params.scale).map_err(|_| unported("Merging complex convex hull facets"))?;
    update_arrange_items(&mut items, &mut [], config, &mut params);
    let bed = Bed::from_points(get_shrink_bedpts(config.get_bed_shape_with_share(true), &params), params.scale);
    arrange(&mut items, &[], &bed, &params, &mut ());
    if !apply_arrange_polys(model, &mut items, params.scale, |_| {}) {
        return Err(unported("Inspecting arrangements across multiple plates"));
    }
    Ok(())
}

#[test]
fn inspect_project_paint() {
    use orca_project::{LoadStrategy, load_bbs_3mf};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../project/examples/fixtures/split.3mf");
    let mut project = load_bbs_3mf(&path, LoadStrategy::LOAD_MODEL).unwrap();
    let result = paint(&project.model, &[]);
    let state = &result["objects"][0]["volumes"][0]["paints"]["supports"]["states"][0];
    assert_eq!(
        state,
        &json!({"state":"ENFORCER","facets":4,"area_mm2":772.9825439453125,
        "bbox":{"min":[-3.,-25.,-5.5],"max":[3.,25.,5.5],"size":[6.,50.,11.]}})
    );
    let v = &mut project.model.objects[0].volumes[0];
    assert!(v.seam_facets.set_triangle_from_string(0, "8"));
    assert!(v.mmu_segmentation_facets.set_triangle_from_string(1, "0C"));
    assert!(v.fuzzy_skin_facets.set_triangle_from_string(2, "4"));
    let result = paint(&project.model, &[]);
    let layers = &result["objects"][0]["volumes"][0]["paints"];
    for (name, label) in [("seam", "BLOCKER"), ("mmu_segmentation", "extruder_3"), ("fuzzy_skin", "FUZZY_SKIN")] {
        assert_eq!(layers[name]["states"][0]["state"], label);
    }
    assert_eq!(result["summary"]["painted_facets_total"], 7);
}
