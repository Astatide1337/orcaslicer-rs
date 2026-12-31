//! CLI::construct_assemble_list. Every copy starts with the translated first object.
use crate::project::Source;
use crate::report::{CONFIG_FILE_ERROR, DATA_FILE_ERROR, FILE_NOT_FOUND, INVALID_PARAMS, Result};
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, Value};
use orca_geometry::Transformation;
use orca_model::{Model, ModelObject};
use orca_plates::AssemblePlate;
use orca_project::assemble::{HeightRange, Object, load_assemble_plate_list};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

fn apply(config: &mut DynamicConfig, params: &BTreeMap<String, String>) -> Result<()> {
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
    for (key, value) in params {
        config.set_deserialize(key, value, &mut ctx).map_err(|_| DATA_FILE_ERROR)?;
    }
    Ok(())
}

fn configure(object: &mut ModelObject, params: &BTreeMap<String, String>, ranges: &[HeightRange]) -> Result<()> {
    apply(&mut object.config, params)?;
    for range in ranges {
        let mut config = DynamicConfig::default();
        apply(&mut config, &range.range_params)?;
        if !range.min_z.is_finite() || !range.max_z.is_finite() {
            return Err(DATA_FILE_ERROR.into());
        }
        object.layer_config_ranges.insert([range.min_z.into(), range.max_z.into()], config);
    }
    Ok(())
}

// Merging drops individual volume ranges. Validate only those surviving
// on the assembled object before layer_height_profile_from_ranges uses them.
fn validate_ranges(object: &ModelObject) -> Result<()> {
    if object
        .layer_config_ranges
        .iter()
        .any(|(_, c)| !c.float("layer_height").is_some_and(|h| h.is_finite() && h >= 0.000001))
    {
        return Err(DATA_FILE_ERROR.into());
    }
    Ok(())
}

fn at<T: Copy + Default>(values: &[T], i: usize) -> T {
    values.get(i).or_else(|| values.first()).copied().unwrap_or_default()
}

fn position(item: &Object, i: usize) -> [f64; 3] {
    let index = if i < item.pos_x.len() { i } else { 0 };
    [&item.pos_x, &item.pos_y, &item.pos_z].map(|v| f64::from(at(v, index)))
}

pub fn load(run: &mut crate::run::Run) -> Result<(Vec<Model>, Source)> {
    let file = run.text("load_assemble_list");
    let mut palette = orca_project::ObjPalette::default();
    let plates = load_assemble_plate_list(Path::new(file), orca_plates::MAX_PLATES)
        .map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { FILE_NOT_FOUND } else { CONFIG_FILE_ERROR })?;
    let mut model = Model::default();
    let mut source = Source::default();
    // Limit both object expansion and the paint trees cloned per copy.
    let mut remaining = 65536usize;
    let mut triangles = 8_000_000usize;
    for plate in plates {
        let mut config = DynamicConfig::default();
        apply(&mut config, &plate.plate_params)?;
        let mut plan = AssemblePlate {
            need_arrange: plate.need_arrange,
            has_wipe_tower_position: config.has("wipe_tower_x") && config.has("wipe_tower_y"),
            ..Default::default()
        };
        let mut merged = BTreeMap::new();
        let mut used = BTreeSet::new();
        for item in plate.objects {
            remaining = remaining.checked_sub(item.count).ok_or(CONFIG_FILE_ERROR)?;
            let path = Path::new(&item.path);
            if !path.exists() {
                return Err(FILE_NOT_FOUND.into());
            }
            if !std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= 256 << 20) {
                return Err(DATA_FILE_ERROR.into());
            }
            let mut name = orca_project::object_name(path);
            name.truncate(name.rfind('.').unwrap_or(name.len()));
            let first = format!("{name}_1");
            let mut temp = Model::default();
            let mut painted = false;
            match path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
                "stl" => orca_project::load_stl(&mut temp, path, Some(&first), 80).map_err(|_| DATA_FILE_ERROR)?,
                "obj" => {
                    let info = orca_project::load_obj(&mut temp, path, Some(&first)).map_err(|_| DATA_FILE_ERROR)?;
                    painted = palette.paint(&mut temp.objects[0], &info).map_err(|_| DATA_FILE_ERROR)?;
                }
                _ => return Err(INVALID_PARAMS.into()),
            }
            let mut base = temp.objects.remove(0);
            triangles = triangles
                .checked_sub(base.volumes[0].mesh.indices().len().saturating_mul(item.count))
                .ok_or(DATA_FILE_ERROR)?;
            if painted {
                used.extend(base.volumes[0].get_extruders(&base.config));
            } else {
                base.config.insert("extruder", Value::Int(item.filaments[0]));
            }
            configure(&mut base, &item.print_params, &item.height_ranges)?;
            base.translate(position(&item, 0));
            for i in 0..item.count {
                let mut object = base.duplicate();
                let filament = at(&item.filaments, i);
                if !painted {
                    used.insert(filament);
                }
                if i > 0 {
                    object.name = format!("{name}_{}", i + 1);
                    object.translate(position(&item, i));
                    if !painted {
                        object.config.insert("extruder", Value::Int(filament));
                    }
                }
                let group = at(&item.assemble_index, i);
                if group > 0 {
                    let index = *merged.entry(group).or_insert_with(|| {
                        let index = model.objects.len();
                        plan.objects.push(index);
                        let target = model.add_object();
                        target.name = format!("assemble_{group}");
                        target.config = object.config.clone();
                        index
                    });
                    for mut volume in object.volumes {
                        volume.config.insert("extruder", Value::Int(object.config.int("extruder").unwrap_or(0)));
                        model.objects[index].volumes.push(volume);
                    }
                } else {
                    plan.objects.push(model.objects.len());
                    model.objects.push(object);
                }
            }
        }
        for (id, index) in merged {
            if let Some(params) = plate.assembled_params.get(&id) {
                configure(&mut model.objects[index], &params.print_params, &params.height_ranges)?;
            }
        }
        plan.filaments_count = used.len();
        let mut data = orca_project::Plate::default();
        data.settings.insert("plater_name".into(), plate.plate_name);
        source.plates.push(data);
        source.assembly.push((plan, config));
    }
    for object in &mut model.objects {
        validate_ranges(object)?;
        object.add_instance(Transformation::default());
    }
    if !palette.colors.is_empty() {
        let mut names = run.list("load_filaments");
        if names.is_empty() || run.extra.has("filament_colour") {
            return Err(INVALID_PARAMS.into());
        }
        if names.len() < palette.colors.len() {
            names.resize(palette.colors.len(), names[0].clone());
            run.given.insert("load_filaments", Value::Strings(names));
        }
        let colors = palette.colors.into_iter().map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}FF")).collect();
        run.extra.insert("filament_colour", Value::Strings(colors));
    }
    Ok((vec![model], source))
}

#[test]
fn height_range_without_height_fails_before_slicing() {
    let mut model = Model::default();
    let range = HeightRange { min_z: 1., max_z: 3., range_params: BTreeMap::from([("wall_loops".into(), "2".into())]) };
    let object = model.add_object();
    configure(object, &BTreeMap::new(), &[range]).unwrap();
    assert_eq!(validate_ranges(object).unwrap_err().code, DATA_FILE_ERROR);
}
