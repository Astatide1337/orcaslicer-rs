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
