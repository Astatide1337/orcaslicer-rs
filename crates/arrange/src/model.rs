//! ModelArrange.cpp. Model order is the correspondence between instances and placements.
use super::*;
use orca_mesh::HullMergeRequired;
use orca_model::{Model, ModelInstance, ModelObject};

pub fn get_instance_arrange_poly(
    obj: &ModelObject,
    inst: &ModelInstance,
    s: Scale,
) -> Result<ArrangePolygon, HullMergeRequired> {
    let mut t = inst.transform;
    let [x, y, z] = t.offset();
    let mut angles = t.decompose().map_or_else(|| t.rotation_angles(), |d| d.angles());
    let rotation = angles[2];
    angles[2] = 0.;
    t.set_offset([0., 0., z]);
    t.set_rotation(angles);
    let contour = obj.convex_hull_2d(t, s)?;
    let b = obj.instance_convex_hull_bounding_box(inst, false)?;
    let mut extrude_ids = vec![];
    for v in obj.volumes.iter().filter(|v| v.is_model_part()) {
        extrude_ids.extend(v.get_extruders_from_multi_material_painting().into_iter().map(|i| i as i32 + 1));
        let id = v.extruder_id(&obj.config);
        if id > 0 {
            extrude_ids.push(id)
        }
    }
    Ok(ArrangePolygon {
        extrude_ids,
        poly: ExPolygon { contour, holes: vec![] },
        translation: Point::new_scale(s, x, y),
        rotation,
        bed_idx: 0,
        name: obj.name.clone(),
        height: b.size()[2],
        z_range: b.defined.then_some([b.min[2], b.max[2]]),
        brim_width: 1.,
        ..Default::default()
    })
}
pub fn get_arrange_polys(model: &Model, s: Scale) -> Result<Vec<ArrangePolygon>, HullMergeRequired> {
    model
        .objects
        .iter()
        .flat_map(|obj| obj.instances.iter().map(move |i| get_instance_arrange_poly(obj, i, s)))
        .collect()
}
/// ModelInstance::apply_arrange_result, leaving rejected instances untouched.
pub fn apply_arrange_result(i: &mut ModelInstance, a: &ArrangePolygon, s: Scale) {
    if a.bed_idx >= 0 {
        let t = &mut i.transform;
        t.set_rotation_axis(Axis::Z, a.rotation);
        t.set_offset([s.unscaled(a.translation.x), s.unscaled(a.translation.y), t.offset()[2]]);
    }
}
pub fn apply_arrange_polys(
    model: &mut Model,
    items: &mut [ArrangePolygon],
    s: Scale,
    mut virtual_bed: impl FnMut(&mut ArrangePolygon),
) -> bool {
    let mut all = true;
    let instances = model.objects.iter_mut().flat_map(|o| &mut o.instances);
    for (a, i) in items.iter_mut().zip(instances) {
        if a.bed_idx != 0 {
            all = false;
            virtual_bed(a);
        }
        apply_arrange_result(i, a, s);
    }
    all
}
pub fn get_arrange_poly(model: &Model, s: Scale) -> Result<ArrangePolygon, HullMergeRequired> {
    let mut pts: Vec<Point> = vec![];
    for item in get_arrange_polys(model, s)? {
        // The reference transforms the accumulated contour before appending each new hull.
        for p in &mut pts {
            *p = p.rotated(item.rotation) + item.translation;
        }
        pts.extend(item.poly.contour.points);
    }
    Ok(ArrangePolygon { poly: ExPolygon { contour: convex_hull(pts), holes: vec![] }, ..Default::default() })
}
pub fn duplicate_objects(model: &mut Model, count: usize) {
    for o in &mut model.objects {
        for i in 0..o.instances.len() {
            let src = o.instances[i].clone();
            for _ in 1..count {
                o.add_instance(src.transform).printable = src.printable;
            }
        }
    }
}
pub fn duplicate(
    model: &mut Model,
    copies: &mut [ArrangePolygon],
    s: Scale,
    mut virtual_bed: impl FnMut(&mut ArrangePolygon),
) {
    for o in &mut model.objects {
        for src in std::mem::take(&mut o.instances) {
            for a in &mut *copies {
                if a.bed_idx != 0 {
                    virtual_bed(a);
                }
                let mut t = src.transform;
                let [x, y, z] = t.offset();
                t.set_offset([x + s.unscaled(a.translation.x), y + s.unscaled(a.translation.y), z]);
                o.add_instance(t).printable = src.printable;
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Temperature {
    High,
    Low,
    Compatible,
}
// MaterialType.cpp and Print.cpp get_filament_temp_type.
fn temperature(material: &str) -> Temperature {
    match material {
        "ABS" | "ABS-CF" | "ABS-GF" | "ASA" | "ASA-CF" | "ASA-GF" | "ASA-AERO" | "PA" | "PA-CF" | "PA-GF" | "PA6"
        | "PA6-CF" | "PA6-GF" | "PA11" | "PA11-CF" | "PA11-GF" | "PA12-CF" | "PAHT" | "PAHT-CF" | "PAHT-GF" | "PC"
        | "PC-CF" | "PC-PBT" | "PCTG" | "PEI-1010" | "PEI-1010-CF" | "PEI-1010-GF" | "PEI-9085" | "PEI-9085-CF"
        | "PEI-9085-GF" | "PEEK" | "PEEK-CF" | "PEEK-GF" | "PEKK" | "PEKK-CF" | "PES" | "PET" | "PET-CF" | "PET-GF"
        | "PETG-CF" | "PI" | "PPA-CF" | "PPA-GF" | "PPS" | "PPS-CF" | "PPSU" | "PSU" | "TPI" | "TPS" => {
            Temperature::High
        }
        "BVOH" | "CoPE" | "EVA" | "FLEX" | "PCL" | "PHA" | "PLA" | "PLA-CF" | "POM" | "PP" | "PP-CF" | "PVA"
        | "PVB" | "SBS" => Temperature::Low,

        _ => Temperature::Compatible,
    }
}
pub fn configured_instance(
    obj: &ModelObject,
    inst: &ModelInstance,
    cfg: &orca_config::DynamicConfig,
    s: Scale,
) -> Result<ArrangePolygon, HullMergeRequired> {
    let mut a = get_instance_arrange_poly(obj, inst, s)?;
    let setting = |key| obj.config.int(key).or_else(|| cfg.int(key)).unwrap_or(0);
    if obj.config.bool("enable_support").or_else(|| cfg.bool("enable_support")).unwrap_or(false) {
        for key in ["support_filament", "support_interface_filament"] {
            let id = setting(key);
            if id > 0 {
                a.extrude_ids.push(id);
            }
        }
        a.has_tree_support = !matches!(setting("support_type"), 0 | 2);
        a.brim_width = if a.has_tree_support { 24. } else { 6. };
    }
    a.extrude_ids.dedup();
    if a.extrude_ids.is_empty() {
        a.extrude_ids.push(1);
    }
    let index = (a.extrude_ids.first().copied().unwrap_or(1) - 1) as usize;
    let at = |key: &str| cfg.ints(key).and_then(|v| v.get(index).or_else(|| v.first())).copied().unwrap_or_default();
    let bed = match cfg.int("curr_bed_type") {
        Some(1) => "cool_plate",
        Some(2) => "eng_plate",
        Some(3) => "hot_plate",
        Some(4) => "textured_plate",
        Some(5) => "textured_cool_plate",
        Some(6) => "supertack_plate",
        _ => "",
    };
    if !bed.is_empty() {
        a.bed_temp = at(&format!("{bed}_temp"));
        a.first_bed_temp = at(&format!("{bed}_temp_initial_layer"));
    }
    a.print_temp = at("nozzle_temperature");
    a.first_print_temp = at("nozzle_temperature_initial_layer");
    a.vitrify_temp = at("temperature_vitrification");
    if let Some(types) = cfg.strings("filament_type") {
        let mut low = false;
        let mut high = false;
        for &id in &a.extrude_ids {
            if let Some(name) = types.get((id - 1) as usize).or_else(|| types.first()) {
                let t = temperature(name);
                low |= t == Temperature::Low;
                high |= t == Temperature::High;
            }
        }
        a.filament_temp_type = match (low, high) {
            (true, false) => Temperature::Low,
            (false, true) => Temperature::High,
            _ => Temperature::Compatible,
        };
    }
    Ok(a)
}

pub fn arrange_objects(
    model: &mut Model,
    bed: &Bed,
    p: &ArrangeParams,
    virtual_bed: impl FnMut(&mut ArrangePolygon),
) -> Result<bool, HullMergeRequired> {
    let mut input = get_arrange_polys(model, p.scale)?;
    arrange(&mut input, &[], bed, p, &mut ());
    Ok(apply_arrange_polys(model, &mut input, p.scale, virtual_bed))
}
pub fn duplicate_and_arrange(
    model: &mut Model,
    count: usize,
    bed: &Bed,
    p: &ArrangeParams,
    virtual_bed: impl FnMut(&mut ArrangePolygon),
) -> Result<(), HullMergeRequired> {
    let mut copies = vec![get_arrange_poly(model, p.scale)?; count];
    arrange(&mut copies, &[], bed, p, &mut ());
    duplicate(model, &mut copies, p.scale, virtual_bed);
    Ok(())
}
pub fn duplicate_objects_and_arrange(
    model: &mut Model,
    count: usize,
    bed: &Bed,
    p: &ArrangeParams,
    virtual_bed: impl FnMut(&mut ArrangePolygon),
) -> Result<bool, HullMergeRequired> {
    duplicate_objects(model, count);
    arrange_objects(model, bed, p, virtual_bed)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn place_and_duplicate() {
        let mut model = Model::default();
        let obj = model.add_object();
        obj.add_volume(orca_mesh::its_make_cube(30., 20., 10.), orca_model::ModelVolumeType::ModelPart);
        obj.add_instance(Transformation::default());
        let bed = Bed::Box(BoundingBox::new(Point::default(), Point::new(200_000_000, 200_000_000)));
        let p = ArrangeParams::default();
        assert!(arrange_objects(&mut model, &bed, &p, |_| panic!()).unwrap());
        let items = get_arrange_polys(&model, p.scale).unwrap();
        assert_eq!(items[0].transformed_poly().contour.extents().center(), bed.bounds().center());
        assert!(duplicate_objects_and_arrange(&mut model, 2, &bed, &p, |_| panic!()).unwrap());
        let items = get_arrange_polys(&model, p.scale).unwrap();
        assert_eq!(items.len(), 2);
        assert!(intersection(&items[0].transformed_poly(), &items[1].transformed_poly()).is_empty());
    }
}
