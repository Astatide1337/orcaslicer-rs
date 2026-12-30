//! Input files and the transformations of the command line.

use crate::project::Source;
use crate::report::{
    DATA_FILE_ERROR, FILE_NOT_FOUND, INVALID_PARAMS, Result, SCALE_TO_FIT_ERROR, UNSUPPORTED_OPERATION, unported,
};
use crate::run::{Run, Stop};
use crate::settings::check_technology;
use orca_config::Value;
use orca_geometry::{BoundingBoxf3, EPSILON, Transformation, Vec3d};
use orca_mesh::Axis;
use orca_model::{Model, ObjectId};
use std::f64::consts::PI;
use std::path::Path;

/// `MAX_CLONEABLE_SIZE`
const MAX_CLONES: i32 = 512;

fn read(run: &Run, file: &str) -> std::result::Result<Model, String> {
    let lower = file.to_ascii_lowercase();
    let path = Path::new(file);
    let mut model = Model::default();
    let failed = "Loading of a model file failed.";
    let extension = lower.rsplit_once('.').map_or("", |p| p.1);
    if matches!(extension, "amf" | "drc" | "glb" | "gltf" | "fbx" | "svg") {
        match extension {
            "svg" => model = orca_project::load_svg_exact(path).map_err(|e| e.to_string())?,
            "amf" => model = orca_project::load_amf(path).map_err(|_| failed)?.0.model,
            "drc" => orca_project::load_drc(&mut model, path).map_err(|_| failed)?,
            "fbx" => model = orca_project::load_fbx(path).map_err(|_| failed)?,
            _ => {
                model = orca_project::load_gltf(path).map_err(|error| {
                    if let Some(detail) = error.get_ref().and_then(|e| e.downcast_ref::<orca_project::GltfDiagnostic>())
                    {
                        let message = format!("Assimp failed to import {file}: {detail}");
                        run.log_error(&format!("AssimpImport: {message}"));
                        run.log_error(&format!("Assimp: failed to load model: {message}, path={file}"));
                    }
                    "The file format is incompatible and cannot be parsed."
                })?
            }
        }
        if model.objects.is_empty() {
            return Err("The supplied file couldn't be read because it's empty.".into());
        }
        for obj in &mut model.objects {
            obj.input_file = file.into();
        }
        add_default_instances(&mut model);
        return Ok(model);
    }
    let mesh = match extension {
        kind @ ("stl" | "oltp") => {
            orca_project::read_stl(path, if kind == "stl" { 80 } else { 256 }).map_err(|_| failed)?
        }
        "obj" => orca_mesh::obj::load_obj(path).map_err(|_| failed)?.0,
        _ => return Err("Unknown file format: input file must have .stl, .obj, or .amf(.xml) extension.".into()),
    };
    orca_project::add_imported_mesh(&mut model, path, None, mesh).map_err(|_| failed)?;
    if model.objects.is_empty() {
        return Err("The supplied file couldn't be read because it's empty.".into());
    }
    add_default_instances(&mut model);
    Ok(model)
}

fn add_default_instances(model: &mut Model) {
    for object in model.objects.iter_mut().filter(|o| o.instances.is_empty()) {
        object.add_instance(Transformation::default());
    }
}

/// The files in the order given and what the first one says if it is a project.
pub fn load(run: &mut Run) -> Result<(Vec<Model>, Source)> {
    if !run.text("load_assemble_list").is_empty() {
        return crate::assembly::load(run);
    }
    let mut models = vec![];
    let mut project = Source::default();
    for (index, file) in run.inputs.clone().iter().enumerate() {
        if !Path::new(file).exists() {
            eprintln!("No such file: {file}");
            return Err(FILE_NOT_FOUND.into());
        }
        // OrcaSlicer.cpp constructs a destination Model (including its wipe
        // tower) before read_from_file returns a second model. These two
        // allocations are observable in the cache file's instance ID.
        ObjectId::allocate(2);
        let (mut model, native) = if file.to_ascii_lowercase().ends_with(".3mf") {
            let (mut model, source) = crate::project::read(run, file, index == 0)?;
            add_default_instances(&mut model);
            let native = source.native;
            if index == 0 {
                check_technology(run, Some(&source.config))?;
                project = source;
            }
            (model, native)
        } else {
            let model = read(run, file).map_err(|e| {
                eprintln!("{file}: {e}");
                DATA_FILE_ERROR
            })?;
            (model, false)
        };
        // The move out of read_from_file constructs a wipe tower before
        // --clone-objects assigns IDs to the new instances.
        ObjectId::allocate(1);
        if native {
            push_model(&mut models, model);
            continue;
        }
        let filament = run.numbers("load_filament_ids").get(index).copied().unwrap_or(0);
        let clones = run.numbers("clone_objects").get(index).copied().unwrap_or(0);
        if filament > run.list("load_filaments").len() as i32 || clones > MAX_CLONES {
            return Err(INVALID_PARAMS.into());
        }
        if clones > 1 {
            clone_objects(&mut model, clones as usize);
        }
        for object in &mut model.objects {
            if filament > 0 {
                object.config.insert("extruder", Value::Int(filament));
            }
            object.ensure_on_bed(false);
        }
        push_model(&mut models, model);
    }
    Ok((models, project))
}

fn push_model(models: &mut Vec<Model>, model: Model) {
    // push_back constructs another wipe tower and vector growth copies the
    // existing models at capacities 1, 2, 4, ... in the Linux build.
    let n = models.len();
    ObjectId::allocate(1 + if n.is_power_of_two() { n } else { 0 });
    models.push(model);
}

fn clone_objects(model: &mut Model, count: usize) {
    for index in 0..model.objects.len() {
        let name = model.objects[index].name.clone();
        for number in 2..=count {
            let mut copy = model.objects[index].duplicate();
            copy.name = format!("{name}_{number}");
            model.objects.push(copy);
        }
        model.objects[index].name = format!("{name}_1");
    }
}

/// All objects in one model.
pub fn merge(mut models: Vec<Model>) -> Option<Model> {
    if models.len() < 2 {
        return models.pop();
    }
    // Model::add_object copies each object into the new model and assigns
    // fresh IDs recursively. File-supplied instance IDs survive the copy.
    let mut merged = Model::default();
    for object in models.into_iter().flat_map(|m| m.objects) {
        let mut copy = object.duplicate();
        for (new, old) in copy.instances.iter_mut().zip(object.instances) {
            new.loaded_id = old.loaded_id;
        }
        merged.objects.push(copy);
    }
    // Clearing the first source model with a backup path initializes
    // _BBS_Backup_Manager::m_temp_model and its wipe tower. Moving the
    // merged model into m_models constructs one more wipe tower.
    ObjectId::allocate(2 + 1);
    Some(merged)
}

/// How the objects get their places.
pub struct Placing {
    pub arrange: bool,
    /// How often they are wanted.
    pub repetitions: usize,
    /// They have been turned to stand better.
    pub oriented: bool,
}

/// Applies the transformations in the order of the command line.
pub fn transform(
    run: &Run,
    models: &mut Option<Model>,
    mut arrange: bool,
    plates: usize,
) -> std::result::Result<Placing, Stop> {
    let mut repetitions = 1;
    let chosen = usize::try_from(run.chosen()).unwrap_or(0);
    let mut to_orient: Vec<ObjectId> = vec![];
    for &key in &run.transforms {
        let number = || run.given.float(key).unwrap_or_default();
        let point = || match run.given.get(key).map(|o| &o.value) {
            Some(Value::Point(p)) => *p,
            _ => [0.; 2],
        };
        let objects = models.iter_mut().flat_map(|m| &mut m.objects);
        match key {
            "assemble" => {
                if !run.numbers("clone_objects").is_empty() {
                    return Err(INVALID_PARAMS.into());
                }
                let Some(model) = models else {
                    eprintln!("Invalid params: --assemble needs at least one input model.");
                    return Err(INVALID_PARAMS.into());
                };
                assemble(model);
            }
            "repetitions" => {
                let count = run.given.int(key).and_then(|n| usize::try_from(n).ok()).unwrap_or(1);
                if count > 1 {
                    if !(1..=plates).contains(&chosen) {
                        run.log_error(&if chosen == 0 {
                            "Invalid params: can not set repetitions when slice all.".to_string()
                        } else {
                            format!("Invalid params:invalid plate {chosen} to slice, total {plates}")
                        });
                        return Err(INVALID_PARAMS.into());
                    }
                    repetitions = count;
                }
            }
            "ensure_on_bed" => {}
            // Only the first of these options could count, and an option counts once.
            "orient" if run.given.int(key) == Some(1) => to_orient = objects.map(|o| o.id).collect(),
            "orient" => {}
            "arrange" => match run.given.int(key) {
                Some(0) => arrange = false,
                Some(1) => arrange = true,
                _ => {}
            },
            "center" => models.iter_mut().for_each(|m| center(m, point())),
            "align_xy" => {
                for model in models.iter_mut() {
                    let min = model.bounding_box_exact().min;
                    let [x, y] = point();
                    let delta = [-(min[0] - x), -(min[1] - y), -min[2]];
                    model.objects.iter_mut().for_each(|o| o.translate(delta));
                }
            }
            "rotate" => objects.for_each(|o| o.rotate(PI * number() / 180., Axis::Z)),
            "rotate_x" => objects.for_each(|o| o.rotate(PI * number() / 180., Axis::X)),
            "rotate_y" => objects.for_each(|o| o.rotate(PI * number() / 180., Axis::Y)),
            "scale" => {
                let ratio = number() as f32;
                if ratio <= 0. {
                    return Err(INVALID_PARAMS.into());
                }
                objects.for_each(|o| o.scale([f64::from(ratio); 3]));
            }
            "scale_to_fit" => {
                let size: Vec3d = match run.given.get(key).map(|o| &o.value) {
                    Some(Value::Point3(p)) => *p,
                    _ => [0.; 3],
                };
                if size.iter().any(|v| *v <= 0.) {
                    eprintln!("--scale-to-fit requires a positive volume");
                    return Err(SCALE_TO_FIT_ERROR.into());
                }
                objects.for_each(|o| o.scale_to_fit(size));
            }
            "cut" | "cut_x" | "cut_y" => {
                eprintln!("Cut operation is not supported yet");
                return Err(Stop::Quiet(INVALID_PARAMS));
            }
            "ground_largest_face" | "repair" if !run.flag(key) => {}
            "convert_unit" => {
                if let Some(model) = models {
                    model.convert_small_units();
                }
            }
            "ground_largest_face" | "ground_face_normal" | "ground_face_point" => {
                let face = ground_face(key, run.text(key)).ok_or_else(|| {
                    run.log_error(&format!(
                        "Invalid params: {key} expects three comma-separated numbers, got \"{}\"",
                        run.text(key)
                    ));
                    INVALID_PARAMS
                })?;
                if let Some(model) = models
                    && let Err(error) = ground(model, face)
                {
                    if error.code == INVALID_PARAMS {
                        run.log_error(&format!("Invalid params: {key}: no face of any object contains the point"));
                    }
                    return Err(error.into());
                }
            }
            "repair" => {
                for object in objects {
                    for volume in &mut object.volumes {
                        match orca_edit::repair_volume(volume, true, |_, _| true) {
                            Err(error) => {
                                let message = format!("repair of {} / {} failed: {error}", object.name, volume.name);
                                // Do not hide unsupported Rust paths behind the default warning filter.
                                if error == "The mesh does not enclose any volume." {
                                    run.log_warning(&message);
                                } else {
                                    run.log_error(&message);
                                }
                            }
                            Ok(stats) => {
                                run.log_info(&format!(
                                    "repair_mesh: welded {} vertices, removed {} triangles, filled {} holes, reversed {} and removed {} shells, fixed {} self-intersections",
                                    stats.welded_vertices, stats.removed_triangles, stats.filled_holes, stats.reversed_shells, stats.removed_shells, stats.fixed_intersections
                                ));
                                if stats.modified {
                                    run.log_info(&format!("repaired {} / {}", object.name, volume.name));
                                }
                            }
                        }
                    }
                }
            }
            "copy" | "split" => {
                return Err(unported(&format!("--{}", key.replace('_', "-"))).into());
            }
            _ => {
                eprintln!("error: option not implemented yet: {key}");
                return Err(UNSUPPORTED_OPERATION.into());
            }
        }
    }
    let objects = models.iter_mut().flat_map(|m| &mut m.objects);
    objects.filter(|o| to_orient.contains(&o.id)).for_each(orca_arrange::orient_object);
    Ok(Placing { arrange, repetitions, oriented: !to_orient.is_empty() })
}

fn assemble(model: &mut Model) {
    // OrcaSlicer.cpp builds a fresh Model. Its identity and wipe tower
    // precede the assembly instance in the printer's object label sequence.
    let objects = std::mem::take(model).objects;
    let whole = model.add_object();
    whole.name = "Assembly".into();
    whole.add_instance(Transformation::default());
    for object in objects {
        let filament = object.config.int("extruder").unwrap_or(0);
        // ModelObject::add_volume(const ModelVolume&) retains the volume ID.
        for mut volume in object.volumes {
            volume.config.insert("extruder", Value::Int(filament));
            if !volume.material_id.is_empty() {
                model.add_material(&volume.material_id);
            }
            model.objects[0].volumes.push(volume);
        }
    }
    // Moving the assembly into m_models constructs another wipe tower.
    ObjectId::allocate(1);
}

fn grow(bounds: &mut BoundingBoxf3, by: BoundingBoxf3) {
    bounds.merge(by.min);
    bounds.merge(by.max);
}

/// Moves the middle of all objects to `point` and everything down to the bed.
fn center(model: &mut Model, point: [f64; 2]) {
    add_default_instances(model);
    let mut all = BoundingBoxf3::default();
    for object in &model.objects {
        for instance in &object.instances {
            grow(&mut all, object.instance_bounding_box(instance, false));
        }
    }
    let middle = all.center();
    let shift = [point[0] - middle[0], point[1] - middle[1], 0.];
    if shift.iter().any(|v| v.abs() >= EPSILON) {
        model.objects.iter_mut().for_each(|o| o.translate_instances(shift));
    }
    let mut first = BoundingBoxf3::default();
    for object in &model.objects {
        grow(&mut first, object.instance_bounding_box(&object.instances[0], false));
    }
    model.objects.iter_mut().for_each(|o| o.translate_instances([0., 0., -first.min[2]]));
}

fn ground_face(key: &str, value: &str) -> Option<orca_edit::GroundFace> {
    use orca_edit::GroundFace;
    if key == "ground_largest_face" {
        return Some(GroundFace::Largest);
    }
    // scanf("%lf,%lf,%lf%n") skips whitespace only before a number.
    if value.split(',').any(|v| v.as_bytes().last().is_some_and(|&c| orca_config::cxx::is_space(c))) {
        return None;
    }
    let xyz: Vec3d = orca_config::cxx::scan_numbers(value, b',')?;
    if !xyz.iter().all(|v| v.is_finite()) {
        return None;
    }
    if key == "ground_face_normal" {
        (xyz.iter().map(|v| v * v).sum::<f64>().sqrt() >= EPSILON).then_some(GroundFace::Normal(xyz))
    } else {
        Some(GroundFace::Point(xyz))
    }
}

fn ground(model: &mut Model, face: orca_edit::GroundFace) -> Result<()> {
    add_default_instances(model);
    let (mut laid, mut missed) = (false, false);
    for object in &mut model.objects {
        for i in 0..object.instances.len() {
            let instance = object.instances[i].matrix(true);
            let planes = crate::inspect::planes(object, instance)?;
            if planes.is_empty() {
                continue;
            }
            if let Some(plane) = face.select(&planes, instance) {
                orca_edit::lay_on_face(object, i, plane.normal).map_err(|_| INVALID_PARAMS)?;
                laid = true;
            } else {
                missed = true;
            }
        }
    }
    if missed && !laid {
        return Err(INVALID_PARAMS.into());
    }
    Ok(())
}

#[test]
fn ground_input_requires_three_finite_components() {
    for bad in ["", "1,0", "1,0,0 ", "1 ,0,0", "NaN,0,0", "1,inf,0", "1,0,0,0"] {
        assert!(ground_face("ground_face_point", bad).is_none(), "{bad}");
    }
    assert!(ground_face("ground_face_normal", "0,0,0").is_none());
    assert!(ground_face("ground_face_point", "0,0,0").is_some());
    assert!(ground_face("ground_face_normal", " 0x1, 0, 0").is_some());
}

#[test]
fn grounding_uses_object_coordinates_and_accepts_a_partial_hit() {
    use orca_edit::GroundFace;
    let mut model = Model::default();
    for size in [20., 5.] {
        model.add_object().add_volume(orca_mesh::its_make_cube(size, 10., 8.), orca_model::ModelVolumeType::ModelPart);
    }
    assert!(ground(&mut model, GroundFace::Point([20.011, 5., 4.])).is_err());
    let before = model.objects[1].instances[0].transform;
    ground(&mut model, GroundFace::Point([20.009, 5., 4.])).unwrap();
    assert_eq!(model.objects[1].instances[0].transform, before);
    let obj = &model.objects[0];
    let inst = &obj.instances[0];
    assert_eq!(obj.instance_bounding_box(inst, false).min[2], 0.);
    assert!(inst.transform.matrix[2][0] < -0.999);
}
