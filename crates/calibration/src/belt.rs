//! Plater::_calib_apply_belt_mode and the two conveyor temperature tests.
use crate::{
    Mode, Params, Project, Result,
    model::{cut, load},
    setup::set,
};
use orca_config::{DynamicConfig as Config, Value, enums::BeltRotationAxis};
use orca_geometry::{EPSILON, Transformation, deg2rad};
use orca_model::{
    Model,
    custom_gcode::{Info, Item, Type},
};

pub fn tilt(c: &Config) -> Option<(f64, BeltRotationAxis)> {
    if !c.bool("belt_printer")? {
        return None;
    }
    let axis = c.enumeration::<BeltRotationAxis>("belt_slice_rotation")?;
    let angle = -deg2rad(c.float("belt_slice_rotation_angle")?);
    (matches!(axis, BeltRotationAxis::X | BeltRotationAxis::Y) && angle.abs() > EPSILON).then_some((angle, axis))
}

pub fn apply(c: &mut Config, m: &mut Model) -> Result<()> {
    let Some((angle, axis)) = tilt(c) else { return Ok(()) };
    c.insert("skirt_loops", Value::Int(0));
    let (s, t) = angle.sin_cos();
    let cancel = Transformation::from_linear(if axis == BeltRotationAxis::X {
        [[1., 0., 0.], [0., t, -s], [0., s, t]]
    } else {
        [[t, 0., s], [0., 1., 0.], [-s, 0., t]]
    });
    let mut items = Vec::new();
    for o in &mut m.objects {
        let [inst] = o.instances.as_mut_slice() else { continue };
        set(
            &mut o.config,
            &[
                ("enable_support", "1"),
                ("support_type", "tree(manual)"),
                ("support_style", "tree_hybrid"),
                ("support_on_build_plate_only", "0"),
                ("support_base_pattern", "rectilinear"),
            ],
        )?;
        let rot = inst.transform.decompose().ok_or("Singular instance")?.rotation;
        inst.transform.set_rotation(
            cancel.compose(Transformation::from_linear(rot)).decompose().ok_or("Singular belt rotation")?.angles(),
        );
        o.ensure_on_bed(false);
        items.push(o);
    }
    // Keep the rows intact and allow room for each support wedge.
    if items.len() > 1 {
        items.sort_by(|a, b| a.instances[0].transform.offset()[1].total_cmp(&b.instances[0].transform.offset()[1]));
        let mut cursor = None;
        for row in
            items.chunk_by_mut(|a, b| b.instances[0].transform.offset()[1] - a.instances[0].transform.offset()[1] <= 1.)
        {
            let mut min = f64::MAX;
            let mut max = f64::MIN;
            for o in row.iter() {
                let bb = o.instance_bounding_box(&o.instances[0], false);
                min = min.min(bb.min[1]);
                max = max.max(bb.max[1]);
            }
            let y = *cursor.get_or_insert(min);
            for o in row {
                o.translate_instances([0., y - min, 0.]);
            }
            cursor = Some(y + (max - min) * (1. + angle.tan().abs()) + 5.);
        }
    }
    Ok(())
}

pub fn temperature(mut settings: Config, params: Params, center: [f64; 3], n: f64) -> Result<Project> {
    let (start, end) = (params.start.round() as i32, params.end.round() as i32);
    for key in ["nozzle_temperature_initial_layer", "nozzle_temperature"] {
        settings.insert(key, Value::Ints(vec![start]));
    }
    settings.insert("resonance_avoidance", Value::Bool(false));
    if params.test_model > 0 {
        let mut model = crate::model::overhang(start, end, center)?;
        let obj = &mut model.objects[0];
        let bb = obj.bounding_box_exact();
        obj.translate_instances([center[0] - bb.center()[0], -bb.min[1], 0.]);
        set(&mut obj.config, &[("brim_type", "no_brim"), ("seam_slope_type", "none"), ("overhang_reverse", "0")])?;
        let pitch =
            74.718 * (settings.float("belt_slice_rotation_angle").unwrap_or(45.) * std::f64::consts::PI / 180.).cos();
        let lead = 70. * settings.float("layer_height").unwrap_or(0.2);
        let mut info = Info { mode: orca_model::custom_gcode::Mode::SingleExtruder, gcodes: vec![] };
        for i in 1..=(start - end) / 5 {
            let temp = start - 5 * i;
            info.gcodes.push(Item {
                print_z: f64::from(i) * pitch + lead,
                kind: Type::Custom,
                extruder: 1,
                color: String::new(),
                extra: format!("M104 S{temp} ; belt temp zone {temp}"),
            });
        }
        model.custom_gcode = info.clone();
        model.plates_custom_gcodes.insert(0, info);
        return Ok(Project { model, object_plates: vec![], settings, params, mode: None });
    }
    let cot = 1. / tilt(&settings).map_or(0., |(a, _)| a.abs()).tan().max(0.1);
    let mut cursor = 20.;
    let mut model = Model::default();
    for i in 0..=(start - end) / 5 {
        let temp = start - i * 5;
        let mut source = load(Mode::Temperature, 0, center)?;
        let mut o = source.objects.remove(0);
        let base = (f64::from(500 - temp) / 5.).round() * 10.;
        if base + 10. < o.bounding_box_exact().size()[2] {
            cut(&mut o, base + 10. - EPSILON, false)?;
        }
        if base > 0. {
            cut(&mut o, base + EPSILON, true)?;
        }
        if (n / 0.4 - 1.).abs() > EPSILON {
            o.scale([n / 0.4; 3]);
        }
        o.name = format!("temp_{temp}");
        o.config.insert("layer_height", Value::Float(n / 2.));
        set(
            &mut o.config,
            &[
                ("alternate_extra_wall", "0"),
                ("seam_slope_type", "none"),
                ("overhang_reverse", "0"),
                ("precise_z_height", "0"),
            ],
        )?;
        o.ensure_on_bed(false);
        let bb = o.instance_bounding_box(&o.instances[0], false);
        o.translate_instances([0., cursor - bb.min[1], 0.]);
        cursor += bb.size()[1] + bb.size()[2] * cot + 5.;
        model.objects.push(o);
    }
    settings.insert("enable_wrapping_detection", Value::Bool(false));
    settings.insert("initial_layer_print_height", Value::Float(n / 2.));
    settings.insert("skirt_loops", Value::Int(0));
    Ok(Project { model, object_plates: vec![], settings, params, mode: Some(Mode::Temperature) })
}
