//! OrcaSlicer.cpp headless arrangement and PartPlate.cpp bed index conversion.
use super::*;
use orca_arrange::{
    ArrangeParams, ArrangePolygon, Bed, apply_arrange_result, arrange, configured_instance, get_shrink_bedpts,
    update_arrange_items,
};
use orca_config::{
    DynamicConfig, Value,
    enums::{BedExcludeVolumeMode, BeltRotationAxis, BrimType, PrintSequence},
};
use orca_geometry::{BoundingBox, Point, Polygon, Scale, convex_hull};
use std::collections::BTreeSet;

#[derive(Default, Debug)]
pub struct AssemblePlate {
    pub objects: Vec<usize>,
    pub need_arrange: bool,
    pub filaments_count: usize,
    pub has_wipe_tower_position: bool,
}

#[derive(Debug)]
pub struct ArrangeOptions {
    pub need_arrange: bool,
    pub filament_color_changed: bool,
    /// Zero selects every plate. The command line numbers individual plates from one.
    pub plate_to_slice: usize,
    pub repetitions: usize,
    pub skip: BTreeSet<usize>,
    pub assemble: Vec<AssemblePlate>,
    pub allow_rotations: bool,
    pub allow_multicolor_oneplate: bool,
    pub avoid_extrusion_cali_region: bool,
    pub align_to_y_axis: Option<bool>,
    pub align_center: [f64; 2],
    pub used_filament_count: usize,
    pub slice_filament_count: usize,
    pub smooth_timelapse: bool,
    pub wrapping_exclude_area: Vec<[f64; 2]>,
    /// The window makes the purge bar of a belt printer itself: `ArrangeJob` leaves it alone, keeps its place free and
    /// lines the parts up along the belt.
    pub purge_tower: bool,
}
impl Default for ArrangeOptions {
    fn default() -> Self {
        Self {
            need_arrange: true,
            filament_color_changed: false,
            plate_to_slice: 0,
            repetitions: 1,
            skip: Default::default(),
            assemble: vec![],
            allow_rotations: false,
            allow_multicolor_oneplate: true,
            avoid_extrusion_cali_region: false,
            align_to_y_axis: None,
            align_center: [0.5; 2],
            used_filament_count: 0,
            slice_filament_count: 0,
            smooth_timelapse: false,
            wrapping_exclude_area: vec![],
            purge_tower: false,
        }
    }
}

pub(crate) fn obstacle(poly: Polygon, bed: usize, name: &str) -> ArrangePolygon {
    ArrangePolygon {
        poly: orca_geometry::ExPolygon { contour: poly, holes: vec![] },
        bed_idx: bed as i32,
        is_virt_object: true,
        height: 1.,
        name: name.into(),
        ..Default::default()
    }
}
pub(crate) fn rectangle(points: &[[f64; 2]], s: Scale) -> Polygon {
    BoundingBox::from_points(&points.iter().map(|&[x, y]| Point::new_scale(s, x, y)).collect::<Vec<_>>(), true)
        .polygon()
}

/// `init_arrange_params`: a rotation about X prints toward +Y and one about Y toward -X, a negative angle flips that,
/// and a leaning layer reaches past the far edge of a part.
pub(crate) fn belt_params(c: &DynamicConfig, p: &mut ArrangeParams) {
    let axis = c.enumeration("belt_slice_rotation").unwrap_or(BeltRotationAxis::X);
    let angle = c.float("belt_slice_rotation_angle").unwrap_or_default();
    let tilted = matches!(axis, BeltRotationAxis::X | BeltRotationAxis::Y) && angle.abs() > EPSILON;
    p.is_belt = true;
    p.belt_axis = usize::from(axis != BeltRotationAxis::Y);
    p.belt_reversed = tilted && (axis == BeltRotationAxis::Y) != (angle < 0.);
    p.belt_tilt_slope =
        if tilted { (1. / (std::f64::consts::PI * angle.abs().clamp(5., 90.) / 180.).tan()) as f32 } else { 0. };
}

/// `prepare_belt_regions`: the strip of the purge bar and the brim along each edge.
pub(crate) fn belt_regions(c: &DynamicConfig, axis: usize, filaments: usize) -> Vec<[[f64; 2]; 2]> {
    let area = c.points("printable_area");
    let edge = |a: usize, end: f64, pick: fn(f64, f64) -> f64| area.iter().map(|p| p[a]).fold(end, pick);
    let min = [0, 1].map(|a| edge(a, f64::INFINITY, f64::min));
    let max = [0, 1].map(|a| edge(a, f64::NEG_INFINITY, f64::max));
    let mut out = vec![];
    if c.bool("enable_belt_purge_tower") == Some(true) && filaments > 1 {
        let least = 2. * (filaments - 1) as f64 - 1.;
        let width = c.float("belt_purge_tower_width").unwrap_or_default().max(least) + 1.;
        let mut strip = [min, max];
        strip[0][1 - axis] = min[1 - axis].max(max[1 - axis] - width);
        out.push(strip);
    }
    let size = |key| c.float(key).unwrap_or_default();
    // The arranger adds the last millimetre to what it keeps free.
    let brim = size("brim_width") + size("brim_object_gap") + size("extra_brim_width") - 1.;
    if c.enumeration("brim_type") != Some(BrimType::NoBrim) && brim > 0. {
        out.extend([
            [min, [min[0] + brim, max[1]]],
            [[max[0] - brim, min[1]], max],
            [min, [max[0], min[1] + brim]],
            [[min[0], max[1] - brim], max],
        ]);
    }
    out
}

fn set_tower(c: &mut DynamicConfig, i: usize, [x, y]: [f64; 2]) -> Result<()> {
    for (key, value) in [("wipe_tower_x", x), ("wipe_tower_y", y)] {
        let mut values = c.floats(key).unwrap_or_default().to_vec();
        values.resize(values.len().max(i + 1), values.first().copied().unwrap_or(value));
        values[i] = value;
        c.set(key, Value::Floats(values)).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn default_tower(c: &DynamicConfig, with_brim: bool) -> [f64; 2] {
    let brim = c.float("prime_tower_brim_width").unwrap_or_default() as f32;
    let margin = 1.
        + if !with_brim {
            0.
        } else if brim < 0. {
            8.
        } else {
            brim
        };
    let x = if c.int("printer_structure") == Some(2) { 0f32 } else { 165. };
    [x.max(margin) as f64, 250f32.max(margin) as f64]
}

impl PartPlateList {
    pub(crate) fn bed_offset(&self, i: usize) -> Point {
        let [x, y] = self.compute_shape_position(i, self.columns());
        Point::new_scale(self.shapes.scale, x, y)
    }
    pub(crate) fn selected_bed(&self, mut i: usize) -> usize {
        for (j, p) in self.plates.iter().enumerate() {
            if p.locked {
                i += 1
            } else if i <= j {
                break;
            }
        }
        i
    }
    pub(crate) fn exclusions(&self, c: &DynamicConfig, o: &ArrangeOptions) -> Vec<ArrangePolygon> {
        let s = self.shapes.scale;
        let mut out = vec![];
        if !o.wrapping_exclude_area.is_empty() {
            let poly = Polygon::new(o.wrapping_exclude_area.iter().map(|&[x, y]| Point::new_scale(s, x, y)).collect());
            out.push(obstacle(poly, 0, "WrappingRegion"));
        }
        if c.has_bed_exclude_volumes() {
            let shared = c.active_bed_exclude_volume_mode() == BedExcludeVolumeMode::Shared;
            for (id, regions) in c.get_bed_excluded_regions_by_extruder().into_iter().enumerate() {
                if shared && id > 0 {
                    break;
                }
                for v in regions {
                    if !v.collision || v.polygon.len() < 3 || (v.has_z_range && v.z_max <= v.z_min + EPSILON) {
                        continue;
                    }
                    let poly =
                        convex_hull(v.polygon.into_iter().map(|[x, y]| Point::new(x.into(), y.into())).collect());
                    let mut a = obstacle(poly, 0, "BedExclusionVolume");
                    a.is_bed_exclusion = true;
                    a.bed_exclusion_extruder_id = if shared { -1 } else { id as i32 };
                    a.z_range = v.has_z_range.then_some([v.z_min, v.z_max]);
                    a.height = (v.z_max - v.z_min).max(0.);
                    out.push(a);
                }
            }
        }
        for region in self.shapes.excluded.chunks_exact(4) {
            out.push(obstacle(rectangle(region, s), 0, "ExcludedRegion"));
        }
        out
    }
    fn towers(
        &self,
        m: &Model,
        c: &mut DynamicConfig,
        o: &ArrangeOptions,
        current: Option<usize>,
        seq: bool,
        count: usize,
    ) -> Result<Vec<ArrangePolygon>> {
        if c.bool("belt_printer") == Some(true) || !c.has("wipe_tower_x") {
            return Ok(vec![]);
        }
        let mut out = vec![];
        let counts = self
            .plates
            .iter()
            .map(|plate| {
                if let Some(info) = o.assemble.get(plate.index) {
                    Ok(info.filaments_count)
                } else if current == Some(plate.index) && o.slice_filament_count > 0 && o.skip.is_empty() {
                    Ok(o.slice_filament_count)
                } else if current.is_none() && o.used_filament_count > 0 {
                    Ok(o.used_filament_count)
                } else {
                    plate.get_extruders_under_cli(m, c, true, true).map(|v| v.len())
                }
            })
            .collect::<Result<Vec<_>>>()?;
        let max = counts.iter().copied().max().unwrap_or(0);
        for bed in 0..if current.is_some() { 1 } else { MAX_PLATES } {
            let i = current.unwrap_or(bed);
            let n = counts.get(i).copied().unwrap_or(max);
            let required = if !o.assemble.is_empty() {
                (!seq && n > 1) || !o.wrapping_exclude_area.is_empty()
            } else if current.is_some() {
                (o.smooth_timelapse || !seq || count <= 1)
                    && (n > 1 || o.smooth_timelapse || !o.wrapping_exclude_area.is_empty())
            } else if o.used_filament_count > 0 {
                true
            } else {
                c.bool("enable_prime_tower") == Some(true)
                    && (!seq || o.smooth_timelapse)
                    && (n > 1 || n > 0 && o.smooth_timelapse)
            };
            if !required {
                continue;
            }
            let j = i.min(self.plates.len() - 1);
            if i == j && (o.used_filament_count > 0 && current.is_none() || !o.assemble.is_empty() || o.repetitions > 1)
            {
                set_tower(c, j, default_tower(c, o.repetitions <= 1))?;
            }
            let single = current.is_some() && o.assemble.is_empty();
            let tower = if single {
                let f = self.plates[j].estimate_wipe_tower_footprint(m, c, n, false)?;
                let b = f.brim_width as f32;
                let w = f.width as f32;
                let h = f.depth as f32;
                let axis = |key, dim: f32, size: f64| {
                    let v = c.floats(key).unwrap_or_default();
                    let x = v.get(j).or_else(|| v.first()).copied().unwrap_or_default() as f32;
                    let end = size as f32;
                    if x + dim + 15. + b > end { end - dim - 15. - b } else { x }.max(15.)
                };
                let x = axis("wipe_tower_x", w, self.size[0]);
                let y = axis("wipe_tower_y", h, self.size[1]);
                let point = |x, y| Point::new(self.shapes.scale.scaled_f32(x), self.shapes.scale.scaled_f32(y));
                TowerPolygon {
                    position: [x as f64, y as f64, 0.],
                    size: [f.width, f.depth, f.height],
                    brim: b,
                    polygon: BoundingBox::new(point(x - b, y - b), point(x + w + b, y + h + b)).polygon(),
                    relocation: Default::default(),
                }
            } else {
                self.plates[j].estimate_wipe_tower_polygon(m, c, n, true, false)?
            };
            if i == j {
                set_tower(c, i, [tower.position[0], tower.position[1]])?;
            }
            let mut a = obstacle(tower.polygon, if o.assemble.is_empty() { bed } else { i }, "WipeTower");
            a.is_wipe_tower = true;
            a.priority = i32::from(single);
            a.height = 0.;
            if single {
                a.rotation = c.float("wipe_tower_rotation_angle").unwrap_or_default() as f32 as f64;
            }
            out.push(a);
        }
        Ok(out)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ArrangeError {
    pub code: i32,
    pub message: String,
}
fn invalid() -> ArrangeError {
    ArrangeError { code: -2, message: "Invalid parameters to the slicer.".into() }
}
fn no_fit() -> ArrangeError {
    ArrangeError { code: -21, message: "An error occurred when auto-arranging object(s).".into() }
}
impl From<String> for ArrangeError {
    fn from(message: String) -> Self {
        Self { code: -21, message }
    }
}
type Outcome = std::result::Result<(), ArrangeError>;

/// Run the arrangement step once CLI input and per-plate settings are loaded.
/// For loose files, pass the new list without preloading object membership.
/// A successful arrange rebuilds membership. Skipping it leaves loose files
/// unassigned, including when only the filament colors changed.
/// Returns how many copies `repetitions` added.
pub fn arrange_cli(
    m: &mut Model,
    plates: &mut PartPlateList,
    c: &mut DynamicConfig,
    o: &ArrangeOptions,
) -> std::result::Result<usize, ArrangeError> {
    let current = o.plate_to_slice.checked_sub(1);
    if plates.plates.is_empty()
        || current.is_some_and(|i| i >= plates.plates.len())
        || (current.is_none() && o.repetitions > 1)
    {
        return Err(invalid());
    }
    if o.need_arrange || o.filament_color_changed {
        for plate in &mut plates.plates {
            if current.is_none_or(|i| plate.index == i) {
                for key in ["thumbnail_file", "thumbnail_no_light_file", "top_file", "pick_file"] {
                    plate.metadata.remove(key);
                }
            }
        }
    }
    if !o.assemble.is_empty() {
        if o.assemble.len() != plates.plates.len()
            || o.assemble.iter().flat_map(|a| &a.objects).any(|&j| j >= m.objects.len())
        {
            return Err(invalid());
        }
        for (i, info) in o.assemble.iter().enumerate() {
            if info.need_arrange {
                run(m, plates, c, o, Some(i), 0)?;
            } else {
                for &j in &info.objects {
                    for inst in &mut m.objects[j].instances {
                        inst.translate(plates.plates[i].origin);
                    }
                }
                if info.filaments_count > 1
                    && !info.has_wipe_tower_position
                    && c.bool("belt_printer") != Some(true)
                    && plates.plates[i].get_real_print_seq(c).0 != PrintSequence::ByObject
                {
                    set_tower(c, i, default_tower(c, false))?;
                }
            }
        }
        for p in &mut plates.plates {
            p.locked = false;
        }
        plates.reload_all_objects(m)?;
        return Ok(0);
    }
    if !o.need_arrange {
        return Ok(0);
    }
    if let Some(i) = current
        && o.repetitions > 1
    {
        // Try the full request first, then bisect. A failed attempt must
        // not leak objects, plate assignments or tower coordinates.
        let (mut low, mut high) = (0, o.repetitions - 1);
        let mut copies = high;
        let mut best = None;
        while copies > low {
            let (mut trial, mut list, mut cfg) = (m.clone(), plates.clone(), c.clone());
            list.plates[i].duplicate_all_instance(&mut trial, copies, &o.skip)?;
            match run(&mut trial, &mut list, &mut cfg, o, current, copies) {
                Ok(()) => {
                    low = copies;
                    best = Some((trial, list, cfg));
                }
                Err(e) if e == no_fit() => high = copies,
                Err(e) => return Err(e),
            }
            copies = low + (high - low) / 2;
        }
        if let Some((trial, list, cfg)) = best {
            *m = trial;
            *plates = list;
            *c = cfg;
        }
        if low + 1 < o.repetitions {
            // The original starts over from a copy of the model, which has no numbers for the files of the objects.
            m.objects.iter_mut().for_each(|o| o.backup_id = None);
        }
        return Ok(low);
    }
    run(m, plates, c, o, current, 0).map(|()| 0)
}

fn run(
    m: &mut Model,
    list: &mut PartPlateList,
    c: &mut DynamicConfig,
    o: &ArrangeOptions,
    current: Option<usize>,
    copies: usize,
) -> Outcome {
    let s = list.shapes.scale;
    let assembly = current.and_then(|i| o.assemble.get(i));
    if let Some(i) = current {
        list.plates[i].locked = false;
    }
    let seq = if let Some(i) = current {
        list.plates[i].get_real_print_seq(c).0 == PrintSequence::ByObject
    } else {
        c.enumeration("print_sequence") == Some(PrintSequence::ByObject)
    };
    let setting = |key| c.float(key).unwrap_or_default() as f32;
    let mut params = ArrangeParams {
        scale: s,
        allow_rotations: o.allow_rotations,
        allow_multi_materials_on_same_plate: o.allow_multicolor_oneplate,
        avoid_extrusion_cali_region: o.avoid_extrusion_cali_region,
        align_to_y_axis: o.align_to_y_axis.unwrap_or_else(|| c.int("printer_structure") == Some(2)),
        align_center: o.align_center,
        is_seq_print: seq,
        bed_shrink: if seq { [5.; 2] } else { [1.; 2] },
        clearance_height_to_rod: setting("extruder_clearance_height_to_rod"),
        clearance_height_to_lid: setting("extruder_clearance_height_to_lid"),
        clearance_radius: setting("extruder_clearance_radius"),
        nozzle_height: setting("nozzle_height"),
        // Of the printer, while the plates may still have the size of another one that the project was made for.
        printable_height: setting("printable_height"),
        ..Default::default()
    };
    let mut selected = vec![];
    let mut keys = vec![];
    let mut unprintable = vec![];
    let mut outside = vec![];
    let mut locked = vec![];
    let objects = assembly.map_or_else(|| (0..m.objects.len()).collect(), |v| v.objects.clone());
    if o.purge_tower && c.bool("belt_printer") == Some(true) {
        belt_params(c, &mut params);
    }
    for j in objects {
        let obj = &m.objects[j];
        if o.purge_tower && obj.config.bool("belt_purge_tower_object") == Some(true) {
            continue;
        }
        for (k, inst) in obj.instances.iter().enumerate() {
            let key = (j, k);
            let mut a = configured_instance(obj, inst, c, s).map_err(|_| no_fit())?;
            let owner = list.find_instance(key);
            let keep = if let Some(i) = current {
                assembly.is_none() && owner != Some(i) && !list.plates[i].intersect_instance(m, key)?
            } else {
                owner.is_some_and(|i| list.plates[i].locked)
            };
            if keep {
                if let Some(i) = owner {
                    a.translation -= list.bed_offset(i);
                    a.bed_idx = i as i32;
                } else {
                    a.bed_idx = MAX_PLATES as i32;
                }
                a.itemid = locked.len();
                locked.push((key, a));
            } else if !inst.printable && assembly.is_none() {
                // With all plates at once the original counts the printable ones here.
                a.itemid = if current.is_none() { selected.len() } else { unprintable.len() };
                outside.push(key);
                unprintable.push(a);
            } else {
                a.itemid = selected.len();
                keys.push(key);
                selected.push(a);
            }
        }
    }
    let mut fixed = list.towers(m, c, o, current, seq, selected.len())?;
    let beds = current.map_or(16, |i| i + 1);
    params.excluded_regions = list.exclusions(c, o);
    for a in &mut params.excluded_regions {
        a.inflation = s.scaled(1.);
        for bed in 0..beds {
            fixed.push(ArrangePolygon { bed_idx: bed as i32, ..a.clone() });
        }
    }
    if params.is_belt && !seq {
        let used = selected.iter().chain(&fixed).filter(|a| !a.is_virt_object).flat_map(|a| a.extrude_ids.iter());
        let regions = belt_regions(c, params.belt_axis, used.copied().collect::<BTreeSet<_>>().len());
        for bed in 0..current.map_or(MAX_PLATES, |i| i + 1) {
            fixed.extend(
                regions.iter().enumerate().map(|(i, r)| obstacle(rectangle(r, s), bed, &format!("BeltRegion{i}"))),
            );
        }
    }
    if assembly.is_some() && o.avoid_extrusion_cali_region {
        for i in 0..beds {
            let mut a = obstacle(rectangle(&[[18., 0.], [240., 15.]], s), i, "NonPreferedRegion");
            a.is_extrusion_cali_object = true;
            fixed.push(a);
        }
    }
    update_arrange_items(&mut selected, &mut fixed, c, &mut params);
    let bed = Bed::from_points(get_shrink_bedpts(c.get_bed_shape_with_share(true), &params), s);
    arrange(&mut selected, &fixed, &bed, &params, &mut ());
    arrange(&mut unprintable, &[], &bed, &params, &mut ());
    let mut last = locked.iter().map(|(_, a)| a.bed_idx).max().unwrap_or(0);
    // Single-object repetitions keep overflow on a virtual bed. Multi-object
    // repetitions retry with fewer copies of the entire group.
    let single = copies > 0 && selected.len() == copies + 1;
    if single && selected.iter().filter(|a| a.bed_idx == 0).count() <= 1 {
        return Err(no_fit());
    }
    for a in &mut selected {
        if let Some(i) = current {
            if a.bed_idx == 0 {
                a.bed_idx = i as i32;
            } else if !single {
                return Err(no_fit());
            } else if a.bed_idx > 0 {
                a.bed_idx = list.plates.len() as i32;
            }
        } else if a.bed_idx >= 0 {
            let i = list.selected_bed(a.bed_idx as usize);
            while list.plates.len() <= i {
                // Only the window gives the new plate a place for its prime tower.
                list.create_plate(m, false)?;
            }
            a.bed_idx = i as i32;
        }
        last = last.max(a.bed_idx);
    }
    for a in &mut unprintable {
        a.bed_idx = last + 1;
    }
    let mut order = vec![0; m.objects.len()];
    for ((j, k), mut a) in
        locked.into_iter().chain(keys.into_iter().zip(selected)).chain(outside.into_iter().zip(unprintable))
    {
        if a.bed_idx < 0 {
            continue;
        }
        if a.bed_idx != MAX_PLATES as i32 {
            a.translation += list.bed_offset(a.bed_idx as usize);
        }
        apply_arrange_result(&mut m.objects[j].instances[k], &a, s);
        if k == 0 {
            order[j] = a.itemid;
        }
    }
    if assembly.is_none() {
        list.rebuild_plates_after_arrangement(m, &order, current.is_none())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use orca_geometry::Transformation;
    use orca_model::ModelVolumeType;

    fn cubes(sizes: &[f64]) -> (Model, PartPlateList, DynamicConfig) {
        let bed = vec![[0., 0.], [200., 0.], [200., 200.], [0., 200.]];
        let mut c = DynamicConfig::full_print_config();
        c.set("printable_area", Value::Points(bed.clone())).unwrap();
        let mut list = PartPlateList::new([200., 200., 240.], Shapes { bed, ..Default::default() });
        let mut m = Model::default();
        for (j, &side) in sizes.iter().enumerate() {
            let obj = m.add_object();
            obj.name = j.to_string();
            obj.add_volume(orca_mesh::its_make_cube(side, side, 10.), ModelVolumeType::ModelPart);
            obj.add_instance(Transformation::default());
        }
        list.reload_all_objects(&m).unwrap();
        (m, list, c)
    }

    // step.cpp layout requests -2 85 6 0 0 0 0 and -1 120 2 20 0 0 0.
    fn check_layout(m: &Model, list: &PartPlateList, expected: &[(Option<usize>, f64, f64)]) {
        assert!(list.unprintable.is_empty());
        assert_eq!(m.objects.len(), expected.len());
        for (j, &(plate, x, y)) in expected.iter().enumerate() {
            assert_eq!(list.find_instance((j, 0)), plate);
            assert_eq!(m.objects[j].instances[0].transform.offset(), [x, y, 0.]);
        }
    }

    #[test]
    fn single_repetitions_restore_or_preserve_overflow() {
        let opts = ArrangeOptions { plate_to_slice: 1, repetitions: 6, ..Default::default() };
        let (mut m, mut list, mut c) = cubes(&[120.]);
        arrange_cli(&mut m, &mut list, &mut c, &opts).unwrap();
        assert_eq!(m.objects.len(), 1);
        assert_eq!(m.objects[0].instances[0].transform.offset(), [0.; 3]);
        let (mut m, mut list, mut c) = cubes(&[85.]);
        arrange_cli(&mut m, &mut list, &mut c, &opts).unwrap();
        assert_eq!(m.objects.len(), 6);
        assert_eq!(list.plates[0].instances().count(), 4);
        check_layout(
            &m,
            &list,
            &[
                (Some(0), 101., 101.),
                (Some(0), 14., 101.),
                (Some(0), 101., 14.),
                (Some(0), 14., 14.),
                (None, 101., -182.5),
                (None, 14., -182.499999),
            ],
        );
    }

    #[test]
    fn loose_files_are_assigned_only_after_arrangement() {
        let (mut m, source, mut c) = cubes(&[50., 60.]);
        let mut list = PartPlateList::new(source.size, source.shapes);
        c.set("wipe_tower_x", Value::Floats(vec![187.])).unwrap();
        c.set("wipe_tower_y", Value::Floats(vec![190.])).unwrap();
        let mut opts = ArrangeOptions { need_arrange: false, used_filament_count: 2, ..Default::default() };
        for changed in [false, true] {
            opts.filament_color_changed = changed;
            arrange_cli(&mut m, &mut list, &mut c, &opts).unwrap();
            assert_eq!(list.plates[0].instances().count(), 0);
            assert!(list.unprintable.is_empty());
            assert_eq!(c.floats("wipe_tower_x").unwrap(), [187.]);
            assert_eq!(c.floats("wipe_tower_y").unwrap(), [190.]);
        }
        opts.need_arrange = true;
        arrange_cli(&mut m, &mut list, &mut c, &opts).unwrap();
        assert_eq!(list.plates[0].instances().collect::<Vec<_>>(), [(0, 0), (1, 0)]);
        assert!(list.unprintable.is_empty());
    }

    #[test]
    fn group_repetitions_and_invalid_plate() {
        let (mut m, mut list, mut c) = cubes(&[85., 85.]);
        let mut opts = ArrangeOptions { repetitions: 6, ..Default::default() };
        assert_eq!(arrange_cli(&mut m, &mut list, &mut c, &opts), Err(invalid()));
        opts.plate_to_slice = 1;
        arrange_cli(&mut m, &mut list, &mut c, &opts).unwrap();
        assert_eq!(m.objects.len(), 4);
        assert_eq!(list.plates[0].instances().count(), 4);
    }

    #[test]
    fn assembly_preserves_local_coordinates_on_manual_plate() {
        let (mut m, mut list, mut c) = cubes(&[50., 20.]);
        list.create_plate(&mut m, false).unwrap();
        let opts = ArrangeOptions {
            assemble: vec![
                AssemblePlate { objects: vec![0], need_arrange: true, ..Default::default() },
                AssemblePlate { objects: vec![1], filaments_count: 2, ..Default::default() },
            ],
            ..Default::default()
        };
        arrange_cli(&mut m, &mut list, &mut c, &opts).unwrap();
        assert_eq!(m.objects[1].instances[0].transform.offset(), list.plates[1].origin);
        assert_eq!(list.find_instance((1, 0)), Some(1));
        assert_eq!(c.floats("wipe_tower_y").unwrap()[1], 250.);
        assert!(!list.plates.iter().any(|p| p.locked));
    }

    #[test]
    fn additional_plate_locked_plate_and_unprintable() {
        let (mut m, mut list, mut c) = cubes(&[120., 120., 20.]);
        m.objects[2].instances[0].printable = false;
        arrange_cli(&mut m, &mut list, &mut c, &Default::default()).unwrap();
        assert_eq!(list.plates.len(), 2);
        check_layout(&m, &list, &[(Some(0), 40., 40.), (None, 90., -150.), (Some(1), 280., 40.)]);
        let key = list.plates[1].instances().next().unwrap();
        let locked = &m.objects[key.0];
        let name = locked.name.clone();
        let before = locked.instances[0].transform.offset();
        list.plates[1].locked = true;
        arrange_cli(&mut m, &mut list, &mut c, &Default::default()).unwrap();
        let locked = m.objects.iter().find(|obj| obj.name == name).unwrap();
        assert_eq!(locked.instances[0].transform.offset(), before);
    }
}
