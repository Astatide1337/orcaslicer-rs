//! Machine-readable model inspection (MeshInspect.cpp and PaintCLI.cpp).
use crate::report::{Result, unported};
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

/// An axis at right angles to two vectors that point in opposite directions, but for rounding. Eigen takes the third
/// column of V of the singular value decomposition, which its `ColPivHouseholderQR` finds alone.
fn common_normal(a: Vec3d, b: Vec3d) -> Vec3d {
    let mut columns = [a, b];
    if dot(b, b).sqrt() > dot(a, a).sqrt() {
        columns.swap(0, 1);
    }
    // Reflects the rows from `k` on. The first number of `essential` is 1 and not stored.
    let reflect = |v: &mut Vec3d, k: usize, essential: [f64; 2], tau: f64| {
        let tail = 2 - k;
        let sum = (0..tail).map(|i| essential[i] * v[k + 1 + i]).reduce(|a, b| a + b).unwrap_or_default() + v[k];
        v[k] -= tau * sum;
        (0..tail).for_each(|i| v[k + 1 + i] -= tau * essential[i] * sum);
    };
    let mut reflections = [([0.; 2], 0.); 2];
    for k in 0..2 {
        let v = columns[k];
        let tail: f64 = v[k + 1..].iter().map(|x| x * x).sum();
        if tail > f64::MIN_POSITIVE {
            let length = (v[k] * v[k] + tail).sqrt();
            let beta = if v[k] >= 0. { -length } else { length };
            let essential = std::array::from_fn(|i| v.get(k + 1 + i).map_or(0., |x| x / (v[k] - beta)));
            reflections[k] = (essential, (beta - v[k]) / beta);
        }
        let (essential, tau) = reflections[k];
        columns[k + 1..].iter_mut().for_each(|c| reflect(c, k, essential, tau));
    }
    let mut axis = [0., 0., 1.];
    for k in [1, 0] {
        reflect(&mut axis, k, reflections[k].0, reflections[k].1);
    }
    axis
}

/// Eigen's `setFromTwoVectors(normal, UnitZ)` and `toRotationMatrix`.
fn flatten(normal: Vec3d) -> Transformation {
    let n = unit(normal);
    let c = n[2];
    let ([x, y, z], w) = if c < -1. + 1e-12 {
        let half = (1. + c.max(-1.)) * 0.5;
        (common_normal(n, [0., 0., 1.]).map(|v| v * (1. - half).sqrt()), half.sqrt())
    } else {
        let s = ((1. + c) * 2.).sqrt();
        ([n[1] * (1. / s), -n[0] * (1. / s), 0.], s * 0.5)
    };
    let (tx, ty, tz) = (2. * x, 2. * y, 2. * z);
    let (twx, twy, twz) = (tx * w, ty * w, tz * w);
    let (txx, txy, txz) = (tx * x, ty * x, tz * x);
    let (tyy, tyz, tzz) = (ty * y, tz * y, tz * z);
    Transformation::from_linear([
        [1. - (tyy + tzz), txy - twz, txz + twy],
        [txy + twz, 1. - (txx + tzz), tyz - twx],
        [txz - twy, tyz + twx, 1. - (txx + tyy)],
    ])
}
#[derive(Clone, Copy)]
struct Plane {
    normal: Vec3d,
    center: Vec3d,
    area: f32,
}

fn plane(normal: Vec3d, mut points: Vec<Vec3d>, instance: Transformation) -> Option<Plane> {
    let (m, inverse) = (instance.block_inverse(), instance.inverse());
    let frame = flatten(std::array::from_fn(|i| dot([m[0][i], m[1][i], m[2][i]], normal)));
    frame.transform_points(&mut points);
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
            Some(h) => {
                let mut part = h.clone().map_err(|_| unported("Merging complex convex hull facets"))?;
                // Loose-file hulls are cached before CLI unit conversion.
                if v.source.from_meters || v.source.from_inches {
                    let scale = if v.source.from_meters { 1000. } else { 25.4_f32 };
                    let mut mesh = orca_mesh::TriangleMesh::new(part);
                    mesh.scale([scale; 3]);
                    part = mesh.into_its();
                }
                part
            }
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
            points.extend(mesh.triangle(f).map(|p| p.map(f64::from)));
            stack.extend(neighbors[f].into_iter().flatten().filter(|&j| !seen[j]));
        }
        instance.transform_points(&mut points);
        if points.len() == 3
            && (0..3).any(|i| {
                let d = sub(points[i], points[(i + 1) % 3]);
                dot(d, d).sqrt() < 1.
            })
        {
            continue;
        }
        faces.push(plane(normal.map(f64::from), points, instance));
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
/// Values of `lay_on_face_planes` for a turned box, to the last digit.
#[test]
fn faces_of_a_turned_box() {
    let mut model = Model::default();
    let object = model.add_object();
    let mut cube = orca_mesh::its_make_cube(20., 20., 5.);
    cube.translate([-10., -10., -2.5]);
    object.add_volume(cube, orca_model::ModelVolumeType::ModelPart);
    object.add_instance(Default::default());
    object.rotate(20. * std::f64::consts::PI / 180., orca_mesh::Axis::Z);
    // Turning twice leaves rounding errors in the matrix, so that no face points straight down.
    for angle in [-1.9198622147485491, -1.919862214748549] {
        object.instances[0].transform.set_rotation_axis(orca_geometry::Axis::Z, angle);
    }
    let turned = object.instances[0].matrix(true);
    let faces = planes(object, turned, &Hulls::default()).unwrap();
    assert_eq!(faces[0].center, [-7.364822524117658e-16, 5.848599474061575e-17, -2.5]);
    assert_eq!(faces[2].center, [3.420201301574707, -9.396925926208496, 5.207072433511076e-16]);
    assert_eq!(faces[3].center, [-9.396925926208496, -3.420201301574707, -1.753117685138573e-16]);
}
