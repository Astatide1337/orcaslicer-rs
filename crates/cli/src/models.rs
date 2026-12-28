//! Input files and the transformations of the command line.

use crate::report::{
    DATA_FILE_ERROR, FILE_NOT_FOUND, INVALID_PARAMS, Result, SCALE_TO_FIT_ERROR, UNSUPPORTED_OPERATION, unported,
};
use crate::run::{Run, Stop};
use orca_config::Value;
use orca_geometry::{BoundingBoxf3, EPSILON, Transformation, Vec3d};
use orca_mesh::Axis;
use orca_model::{Model, ObjectId};
use orca_project::{load_obj, load_stl};
use std::f64::consts::PI;
use std::path::Path;

/// `MAX_CLONEABLE_SIZE`
const MAX_CLONES: i32 = 512;

fn read(file: &str) -> std::result::Result<Model, String> {
    let lower = file.to_ascii_lowercase();
    let path = Path::new(file);
    let mut model = Model::default();
    let loaded = match lower.rsplit_once('.').map_or("", |p| p.1) {
        "stl" => load_stl(&mut model, path, None, 80),
        "oltp" => load_stl(&mut model, path, None, 256),
        "obj" => load_obj(&mut model, path, None).map(|_| ()),
        _ => return Err("Unknown file format: input file must have .stl, .obj, or .amf(.xml) extension.".into()),
    };
    loaded.map_err(|_| "Loading of a model file failed.")?;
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

pub fn load(run: &mut Run) -> Result<Vec<Model>> {
    let mut models = vec![];
    for (index, file) in run.inputs.iter().enumerate() {
        if !Path::new(file).exists() {
            eprintln!("No such file: {file}");
            return Err(FILE_NOT_FOUND.into());
        }
        let extension = Path::new(file).extension().unwrap_or_default().to_ascii_lowercase();
        if ["3mf", "amf", "svg", "drc", "glb", "gltf", "fbx", "step", "stp"].iter().any(|e| extension == *e) {
            return Err(unported(&format!("Loading .{} files", extension.to_string_lossy())));
        }
        let mut model = read(file).map_err(|e| {
            eprintln!("{file}: {e}");
            DATA_FILE_ERROR
        })?;
        let filament = run.numbers("load_filament_ids").get(index).copied().unwrap_or(0);
        let clones = run.numbers("clone_objects").get(index).copied().unwrap_or(0);
        if filament > run.list("load_filaments").len() as i32 || clones > MAX_CLONES {
            eprintln!("invalid filament_id or clone count at index {}", index + 1);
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
        models.push(model);
    }
    Ok(models)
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
pub fn merge(models: Vec<Model>) -> Option<Model> {
    models.into_iter().reduce(|mut all, model| {
        all.objects.extend(model.objects);
        all
    })
}

/// Applies the transformations in the order of the command line. Returns whether objects have to be arranged.
pub fn transform(run: &Run, models: &mut Option<Model>) -> std::result::Result<bool, Stop> {
    let mut arrange = true;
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
            "repetitions" if run.given.int(key).unwrap_or(0) > 1 => return Err(INVALID_PARAMS.into()),
            "repetitions" | "ensure_on_bed" => {}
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
            "convert_unit"
            | "copy"
            | "split"
            | "repair"
            | "ground_largest_face"
            | "ground_face_normal"
            | "ground_face_point" => {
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
    Ok(arrange)
}

fn assemble(model: &mut Model) {
    let objects = std::mem::take(&mut model.objects);
    let whole = model.add_object();
    whole.name = "Assembly".into();
    whole.add_instance(Transformation::default());
    for object in objects {
        let filament = object.config.int("extruder").unwrap_or(0);
        for mut volume in object.duplicate().volumes {
            volume.config.insert("extruder", Value::Int(filament));
            whole.volumes.push(volume);
        }
    }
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
