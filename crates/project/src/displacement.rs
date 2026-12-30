//! BBS texture displacement stacks. The source "path" is descriptive only.
use super::{Result, bad};
use orca_model::DisplacementStack;
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) const DIR: &str = "Metadata/texture_displacement/";

fn slot(layer: &Value) -> Option<usize> {
    layer.get("slot")?.as_u64().filter(|&n| n < 8).map(|n| n as usize)
}

pub(super) fn read(
    path: &str,
    parts: &BTreeMap<String, Vec<u8>>,
    budget: &mut usize,
) -> Result<Option<DisplacementStack>> {
    let Some(settings) = parts.get(path).filter(|_| path.starts_with(DIR)) else { return Ok(None) };
    *budget = budget.checked_sub(settings.len()).ok_or_else(bad)?;
    let Ok(root) = serde_json::from_slice::<Value>(settings) else { return Ok(None) };
    let Some(layers) = root["layers"].as_array() else { return Ok(None) };
    let mut images = [const { None }; 8];
    let mut seen = [false; 8];
    for layer in layers.iter().filter(|v| v.is_object()) {
        let Some(i) = slot(layer) else { return Ok(None) };
        if seen[i] {
            return Ok(None);
        }
        seen[i] = true;
        if let Some(bytes) = layer["path_in_3mf"]
            .as_str()
            .filter(|p| p.starts_with(DIR))
            .and_then(|p| parts.get(p))
            .filter(|b| !b.is_empty())
        {
            *budget = budget.checked_sub(bytes.len()).ok_or_else(bad)?;
            images[i] = Some(bytes.clone());
        }
    }
    Ok(seen.contains(&true).then(|| DisplacementStack { settings: settings.clone(), images }))
}

pub(super) fn write(
    id: usize,
    data: &DisplacementStack,
    add: &mut impl FnMut(&str, &[u8]) -> Result<()>,
) -> Result<String> {
    // Use a fresh id per part even when volumes share a mesh or came from
    // different projects that happened to use the same archive paths.
    let mut root: Value = serde_json::from_slice(&data.settings).map_err(|_| bad())?;
    for layer in root["layers"].as_array_mut().ok_or_else(bad)?.iter_mut().filter(|v| v.is_object()) {
        let i = slot(layer).ok_or_else(bad)?;
        let path = if let Some(bytes) = &data.images[i] {
            let name = format!("{DIR}{id}_{i}.png");
            add(&name, bytes)?;
            name
        } else {
            String::new()
        };
        layer["path_in_3mf"] = Value::String(path);
    }
    let path = format!("{DIR}{id}.json");
    add(&path, &serde_json::to_vec(&root).map_err(|_| bad())?)?;
    Ok(path)
}

#[test]
fn archives_keep_each_parts_stack_without_reading_local_paths() {
    use super::{LoadStrategy, SaveStrategy, load_bbs_3mf, store_bbs_3mf};
    use std::io::Write;
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/saved.3mf");
    let mut project = load_bbs_3mf(&source, LoadStrategy::LOAD_MODEL).unwrap();
    let object = &mut project.model.objects[0];
    let mesh = object.volumes[0].mesh.clone();
    object.add_shared_volume(mesh, super::Kind::ModelPart);
    let path = format!("{DIR}99.json");
    let image = format!("{DIR}99_2.png");
    let settings = serde_json::to_vec(&serde_json::json!({
        "options":{"active_slot":2},"layers":[
            {"slot":2,"name":"Bark","depth_mm":1.25,"path_in_3mf":image},
            {"slot":1,"path":source,"path_in_3mf":"3D/3dmodel.model"}
        ]
    }))
    .unwrap();
    for (i, volume) in object.volumes.iter_mut().enumerate() {
        let parts = BTreeMap::from([
            (path.clone(), settings.clone()),
            (image.clone(), vec![i as u8]),
            ("3D/3dmodel.model".into(), vec![9]),
        ]);
        let mut budget = settings.len();
        assert!(read(&path, &parts, &mut budget).is_err());
        volume.displacement = read(&path, &parts, &mut (settings.len() + 1)).unwrap().map(Into::into);
    }
    let count = object.volumes.len();
    project.parts.clear();
    for flags in
        [SaveStrategy::SHARE_MESH, SaveStrategy::SPLIT_MODEL | SaveStrategy::SHARE_MESH | SaveStrategy::SKIP_STATIC]
    {
        let bytes = store_bbs_3mf(&project, flags).unwrap();
        let tmp = std::env::temp_dir().join(format!("orca-bark-{}.3mf", std::process::id()));
        std::fs::File::create_new(&tmp).unwrap().write_all(&bytes).unwrap();
        let loaded = load_bbs_3mf(&tmp, LoadStrategy::LOAD_MODEL);
        std::fs::remove_file(tmp).unwrap();
        let loaded = loaded.unwrap();
        assert_eq!(loaded.model.objects[0].volumes.len(), count);
        for (i, v) in loaded.model.objects[0].volumes.iter().enumerate() {
            let data = v.displacement.as_ref().unwrap();
            assert_eq!(data.images[2], Some(vec![i as u8]));
            assert!(data.images[1].is_none());
            let json: Value = serde_json::from_slice(&data.settings).unwrap();
            assert_eq!(json["options"]["active_slot"], 2);
            assert_eq!(json["layers"][0]["name"], "Bark");
            assert_eq!(json["layers"][0]["depth_mm"], 1.25);
            assert_eq!(json["layers"][1]["path_in_3mf"], "");
        }
    }
}
