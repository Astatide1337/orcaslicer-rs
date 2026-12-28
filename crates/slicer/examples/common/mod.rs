use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
use orca_geometry::Transformation;
use orca_mesh::IndexedTriangleSet;
use orca_model::custom_gcode::{Item, Type};
use orca_model::{Model, ModelVolumeType};
use serde_json::Value;
use std::collections::BTreeMap;
fn floats(v: &Value) -> Vec<f64> {
    v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect()
}
fn matrix(v: &Value) -> Transformation {
    let m = floats(v);
    Transformation { matrix: [0, 1, 2].map(|i| m[4 * i..4 * i + 4].try_into().unwrap()) }
}
pub fn deserialize(config: &mut DynamicConfig, values: &Value) {
    for (key, value) in values.as_object().unwrap() {
        let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
        config.set_deserialize(key, value.as_str().unwrap(), &mut context).unwrap();
    }
}
pub fn read_model(objects: &Value) -> Model {
    let mut model = Model::default();
    for r in objects.as_array().unwrap() {
        let object = model.add_object();
        deserialize(&mut object.config, &r["config"]);
        for r in r["volumes"].as_array().unwrap() {
            let vertices = r["vertices"].as_array().unwrap().iter().map(|v| {
                let v = floats(v);
                [v[0] as f32, v[1] as f32, v[2] as f32]
            });
            let faces = r["faces"].as_array().unwrap().iter().map(|f| {
                let f = floats(f);
                [0, 1, 2].map(|i| f[i] as usize)
            });
            use ModelVolumeType::*;
            let kinds = [ModelPart, NegativeVolume, ParameterModifier, SupportBlocker, SupportEnforcer];
            let mesh = IndexedTriangleSet::new(vertices.collect(), faces.collect()).unwrap();
            let volume = object.add_volume(mesh, kinds[r["type"].as_u64().unwrap() as usize]);
            volume.transform = matrix(&r["matrix"]);
            deserialize(&mut volume.config, &r["config"]);
            for (facets, texts) in
                [(&mut volume.mmu_segmentation_facets, &r["colors"]), (&mut volume.fuzzy_skin_facets, &r["fuzzy"])]
            {
                let texts: BTreeMap<usize, &str> =
                    texts.as_object().unwrap().iter().map(|(k, v)| (k.parse().unwrap(), v.as_str().unwrap())).collect();
                for (face, text) in texts {
                    facets.set_triangle_from_string(face, text);
                }
            }
        }
        for i in r["instances"].as_array().unwrap() {
            object.add_instance(matrix(i));
        }
        for range in r["ranges"].as_array().unwrap() {
            let heights = [0, 1].map(|i| range[i].as_f64().unwrap());
            let same = object.layer_config_ranges.iter().find(|(h, _)| *h == heights);
            let mut config = same.map_or_else(DynamicConfig::default, |(_, c)| c.clone());
            deserialize(&mut config, &range[2]);
            object.layer_config_ranges.insert(heights, config);
        }
    }
    for change in objects[0]["tool_changes"].as_array().into_iter().flatten() {
        let v = floats(change);
        let item = Item {
            print_z: v[0],
            kind: Type::ToolChange,
            extruder: v[1] as u32,
            color: String::new(),
            extra: String::new(),
        };
        model.custom_gcode.gcodes.push(item);
    }
    model
}
