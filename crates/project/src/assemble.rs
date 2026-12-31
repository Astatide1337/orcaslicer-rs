//! CLI plate lists from Format/AssembleList.cpp.
use super::*;
use serde::Deserialize;
type Params = BTreeMap<String, String>;

#[derive(Debug, Deserialize)]
pub struct HeightRange {
    pub min_z: f32,
    pub max_z: f32,
    pub range_params: Params,
}
#[derive(Debug, Deserialize)]
pub struct AssembledParams {
    pub assemble_index: i32,
    #[serde(default)]
    pub print_params: Params,
    #[serde(default)]
    pub height_ranges: Vec<HeightRange>,
}
#[derive(Debug, Deserialize)]
pub struct Object {
    pub path: String,
    pub count: usize,
    pub filaments: Vec<i32>,
    #[serde(default)]
    pub assemble_index: Vec<i32>,
    #[serde(default)]
    pub pos_x: Vec<f32>,
    #[serde(default)]
    pub pos_y: Vec<f32>,
    #[serde(default)]
    pub pos_z: Vec<f32>,
    #[serde(default)]
    pub print_params: Params,
    #[serde(default)]
    pub height_ranges: Vec<HeightRange>,
}
#[derive(Debug, Deserialize)]
pub struct Plate {
    pub plate_name: String,
    pub need_arrange: bool,
    pub objects: Vec<Object>,
    #[serde(default)]
    pub plate_params: Params,
    #[serde(default, deserialize_with = "indexed")]
    pub assembled_params: BTreeMap<i32, AssembledParams>,
}
fn indexed<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<BTreeMap<i32, AssembledParams>, D::Error> {
    let mut map = BTreeMap::new();
    for p in Vec::<AssembledParams>::deserialize(d)? {
        map.entry(p.assemble_index).or_insert(p);
    }
    Ok(map)
}
pub fn load_assemble_plate_list(path: &Path, max_plate_count: usize) -> Result<Vec<Plate>> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > LIMIT {
        return Err(bad());
    }
    parse(io::BufReader::new(file), max_plate_count)
}
fn parse(data: impl Read, max_plate_count: usize) -> Result<Vec<Plate>> {
    #[derive(Deserialize)]
    struct List {
        plates: Vec<Plate>,
    }
    let List { plates } = serde_json::from_reader(data).map_err(|_| bad())?;
    if plates.is_empty() || plates.len() > max_plate_count {
        return Err(bad());
    }
    for p in &plates {
        if p.objects.is_empty() {
            return Err(bad());
        }
        for o in &p.objects {
            if o.count == 0
                || o.count > i32::MAX as usize
                || o.filaments.is_empty()
                || o.filaments.iter().any(|&id| id < 0)
                || [o.filaments.len(), o.assemble_index.len(), o.pos_x.len(), o.pos_y.len(), o.pos_z.len()]
                    .into_iter()
                    .any(|n| n > 1 && n != o.count)
            {
                return Err(bad());
            }
        }
    }
    Ok(plates)
}
#[test]
fn broadcasts_and_plate_limit() {
    let json=br#"{"plates":[{"plate_name":"one","need_arrange":true,"objects":[{"path":"cube.obj","count":3,"filaments":[1],"pos_z":[1,2,3]}],"assembled_params":[{"assemble_index":1},{"assemble_index":1,"print_params":{"wall_loops":"2"}}]}]}"#;
    assert!(parse(&json[..], 0).is_err());
    let plates = parse(&json[..], 1).unwrap();
    assert!(plates[0].assembled_params[&1].print_params.is_empty());
    let wrong = String::from_utf8_lossy(json).replace("[1,2,3]", "[1,2]");
    assert!(parse(wrong.as_bytes(), 1).is_err());
}

/// Scenarios from the pinned tests/libslic3r/test_assemble_list.cpp.
#[cfg(test)]
mod upstream {
    use super::*;
    use serde_json::{Value, json};
    const MAX_PLATES: usize = 36;

    fn load(root: &Value) -> Result<Vec<Plate>> {
        parse(root.to_string().as_bytes(), MAX_PLATES)
    }
    /// One plate with one object of three clones, which every optional field accepts.
    fn valid_list() -> Value {
        let ranges = json!([{ "min_z": 0, "max_z": 5, "range_params": { "layer_height": "0.1" } }]);
        json!({"plates": [{
            "plate_name": "plate",
            "need_arrange": false,
            "objects": [{ "path": "cube.stl", "count": 3, "filaments": [1], "height_ranges": ranges }],
            "assembled_params": [{ "assemble_index": 1, "height_ranges": ranges }]
        }]})
    }
    fn with(pointer: &str, value: Value) -> Value {
        let mut root = valid_list();
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        match root.pointer_mut(parent).unwrap() {
            Value::Object(map) => {
                map.insert(key.into(), value);
            }
            list => list[key.parse::<usize>().unwrap()] = value,
        }
        root
    }

    #[test]
    fn a_valid_list_parses_into_its_plates_and_objects() {
        let plates = load(&json!({"plates": [
            {
                "plate_name": "first",
                "need_arrange": true,
                "plate_params": { "curr_bed_type": "Textured PEI Plate" },
                "objects": [
                    {
                        "path": "a.stl", "count": 2, "filaments": [1, 3], "assemble_index": [1],
                        "pos_x": [10.5, 20.5], "pos_y": [30], "pos_z": [0, 1],
                        "print_params": { "sparse_infill_density": "30%" },
                        "height_ranges": [{ "min_z": 1.5, "max_z": 4, "range_params": { "layer_height": "0.12" } }]
                    },
                    { "path": "b.stl", "count": 1, "filaments": [0] }
                ],
                "assembled_params": [{ "assemble_index": 1, "print_params": { "wall_loops": "4" } }]
            },
            { "plate_name": "second", "need_arrange": false,
              "objects": [{ "path": "c.stl", "count": 1, "filaments": [2] }] }
        ]}))
        .unwrap();
        assert_eq!(plates.len(), 2);
        let first = &plates[0];
        assert_eq!((first.plate_name.as_str(), first.need_arrange), ("first", true));
        assert_eq!(first.plate_params["curr_bed_type"], "Textured PEI Plate");
        assert_eq!(first.objects.len(), 2);
        let a = &first.objects[0];
        assert_eq!((a.path.as_str(), a.count), ("a.stl", 2));
        assert_eq!((&a.filaments[..], &a.assemble_index[..]), (&[1, 3][..], &[1][..]));
        assert_eq!((&a.pos_x[..], &a.pos_y[..], &a.pos_z[..]), (&[10.5, 20.5][..], &[30.][..], &[0., 1.][..]));
        assert_eq!(a.print_params["sparse_infill_density"], "30%");
        assert_eq!(a.height_ranges.len(), 1);
        assert_eq!((a.height_ranges[0].min_z, a.height_ranges[0].max_z), (1.5, 4.));
        assert_eq!(a.height_ranges[0].range_params["layer_height"], "0.12");
        let b = &first.objects[1];
        assert_eq!((b.path.as_str(), b.count, &b.filaments[..]), ("b.stl", 1, &[0][..]));
        assert!(b.pos_x.is_empty() && b.assemble_index.is_empty());
        assert_eq!(first.assembled_params[&1].print_params["wall_loops"], "4");
        let second = &plates[1];
        assert_eq!((second.plate_name.as_str(), second.need_arrange), ("second", false));
        assert_eq!(second.objects.len(), 1);
        assert_eq!((second.objects[0].path.as_str(), &second.objects[0].filaments[..]), ("c.stl", &[2][..]));
        assert!(load(&valid_list()).is_ok());
    }

    #[test]
    fn filament_ids_and_per_clone_lists_are_checked() {
        let filaments = |v: Value| load(&with("/plates/0/objects/0/filaments", v)).is_ok();
        for bad in [json!([]), json!([-1]), json!([1, -2, 1])] {
            assert!(!filaments(bad));
        }
        assert!(filaments(json!([0])) && filaments(json!([0, 1, 0])));
        // The fixture object has 3 clones.
        for key in ["filaments", "assemble_index", "pos_x", "pos_y", "pos_z"] {
            let pointer = format!("/plates/0/objects/0/{key}");
            for size in 1..=4 {
                let ok = load(&with(&pointer, json!(vec![1; size]))).is_ok();
                assert_eq!(ok, size == 1 || size == 3, "{key} {size}");
            }
            if key != "filaments" {
                assert!(load(&with(&pointer, json!([]))).is_ok(), "{key}");
            }
        }
    }

    #[test]
    fn missing_and_mistyped_fields_are_rejected() {
        for pointer in [
            "/plates",
            "/plates/0/objects/0/filaments",
            "/plates/0/objects/0/height_ranges/0/min_z",
            "/plates/0/objects/0/height_ranges/0/max_z",
            "/plates/0/objects/0/height_ranges/0/range_params",
            "/plates/0/assembled_params/0/assemble_index",
            "/plates/0/assembled_params/0/height_ranges/0/min_z",
            "/plates/0/assembled_params/0/height_ranges/0/max_z",
            "/plates/0/assembled_params/0/height_ranges/0/range_params",
        ] {
            let mut root = valid_list();
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            assert!(root.pointer_mut(parent).unwrap().as_object_mut().unwrap().remove(key).is_some());
            assert!(load(&root).is_err(), "{pointer}");
        }
        for pointer in [
            "/plates/0/plate_name",
            "/plates/0/need_arrange",
            "/plates/0/objects/0/path",
            "/plates/0/objects/0/count",
            "/plates/0/objects/0/filaments",
            "/plates/0/objects/0/pos_x",
        ] {
            assert!(load(&with(pointer, json!({}))).is_err(), "{pointer}");
        }
    }

    #[test]
    fn plate_and_clone_counts_are_bounded() {
        assert!(load(&with("/plates", json!([]))).is_err());
        let plate = valid_list()["plates"][0].clone();
        assert!(load(&with("/plates", json!(vec![plate.clone(); MAX_PLATES]))).is_ok());
        assert!(load(&with("/plates", json!(vec![plate; MAX_PLATES + 1]))).is_err());
        assert!(load(&with("/plates/0/objects", json!([]))).is_err());
        for count in [0, -1] {
            assert!(load(&with("/plates/0/objects/0/count", json!(count))).is_err(), "{count}");
        }
    }

    #[test]
    fn malformed_and_missing_files() {
        for text in ["", "{\"plates\": [", "not json"] {
            assert!(parse(text.as_bytes(), MAX_PLATES).is_err(), "{text:?}");
        }
        let missing = std::env::temp_dir().join(format!("no-assemble-list-{}.json", std::process::id()));
        let error = load_assemble_plate_list(&missing, MAX_PLATES).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
