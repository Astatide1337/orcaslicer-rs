//! Machine-readable model inspection (MeshInspect.cpp and PaintCLI.cpp).
use crate::report::{Result, unported};
use orca_geometry::{BoundingBoxf3, Transformation};
use orca_mesh::IndexedTriangleSet;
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

pub fn planes(o: &ModelObject, instance: Transformation) -> Result<Vec<orca_edit::Plane>> {
    orca_edit::instance_planes(o, instance).map_err(|_| unported("Merging complex convex hull facets"))
}

pub fn mesh(model: &Model, sources: &[String]) -> Result<Value> {
    let mut objects = vec![];
    for o in &model.objects {
        let count = o.facets_count();
        let mut obj = json!({"name":o.name,"triangle_count":count,"instance_count":o.instances.len(),"bbox_object":bbox(o.raw_mesh_bounding_box())});
        if let Some(inst) = o.instances.first() {
            let faces = planes(o, inst.matrix(true))?;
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
    let faces = planes(object, turned).unwrap();
    assert_eq!(faces[0].center, [-7.364822524117658e-16, 5.848599474061575e-17, -2.5]);
    assert_eq!(faces[2].center, [3.420201301574707, -9.396925926208496, 5.207072433511076e-16]);
    assert_eq!(faces[3].center, [-9.396925926208496, -3.420201301574707, -1.753117685138573e-16]);
}
