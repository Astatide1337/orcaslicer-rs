//! BeltPurgeTower.cpp: a belt printer purges into a bar beside the parts. It is a normal object, kept in step with
//! the parts and the settings.
use crate::scene::Scene;
use orca_config::{DynamicConfig, Value, enums::BeltRotationAxis, enums::PrintSequence, mixer};
use orca_model::{ModelObject, ModelVolumeType};
use std::{
    collections::BTreeSet,
    f64::consts::{FRAC_PI_2, PI},
};

const GAP: f64 = 1.;

/// `Geometry::deg2rad`.
fn radians(degrees: f64) -> f64 {
    PI * degrees / 180.
}

pub fn is_prism(o: &ModelObject) -> bool {
    o.config.bool("belt_purge_tower_object") == Some(true)
}

/// What the parts of a plate ask for. The filaments count from 1.
#[derive(Debug, Default)]
pub struct Parts {
    pub filaments: BTreeSet<i32>,
    pub min: [f64; 2],
    pub max: [f64; 2],
    pub top: f64,
    pub origin: [f64; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The inputs. An existing bar stays while they do.
    pub key: [i64; 15],
    pub bars: usize,
    pub bar_width: f64,
    pub length: f64,
    pub height: f64,
    pub center: [f64; 2],
    belt_is_y: bool,
}

pub fn plan(c: &DynamicConfig, p: &Parts) -> Plan {
    let on = |key| c.bool(key) == Some(true);
    let n = p.filaments.len();
    let layer = c.float("layer_height").unwrap_or(0.2);
    let axis = c.enumeration("belt_slice_rotation").unwrap_or(BeltRotationAxis::X);
    // The belt runs across the axis that the gantry leans about.
    let (belt, lateral) = if axis == BeltRotationAxis::Y { (0, 1) } else { (1, 0) };
    let theta = match c.float("belt_slice_rotation_angle") {
        Some(a) if matches!(axis, BeltRotationAxis::X | BeltRotationAxis::Y) && a.abs() > 1e-4 => {
            radians(a.abs()).clamp(radians(5.), FRAC_PI_2)
        }
        _ => FRAC_PI_2,
    };
    let (sin, cot) = (theta.sin(), theta.cos() / theta.sin());
    let bars = n.saturating_sub(1).max(1);
    let gaps = (bars - 1) as f64 * GAP;
    let width = (bars as f64 + gaps).max(c.float("belt_purge_tower_width").unwrap_or(35.));

    let mut flush = c.float("prime_volume").unwrap_or(45.);
    if on("purge_in_prime_tower") && on("single_extruder_multi_material") {
        let heads = c.floats("nozzle_diameter").map_or(1, <[f64]>::len).max(1);
        let matrix = c.floats("flush_volumes_matrix").unwrap_or_default();
        let matrix = &matrix[..matrix.len() / heads];
        let total = ((matrix.len() as f64).sqrt() + 0.5) as i32;
        let used = || p.filaments.iter().filter(|&&f| f <= total);
        let most = used()
            .flat_map(|i| used().filter(move |j| *j != i).map(move |j| matrix[((i - 1) * total + j - 1) as usize]))
            .fold(0., f64::max);
        if most > 0. {
            flush = most * c.floats("flush_multiplier").and_then(|v| v.first().copied()).unwrap_or(1.);
        }
    }
    // Each slice has to hold what the filament changes of one layer purge, with room to spare.
    let height = (1.6 * ((n as f64 - 1.) * flush) * sin / ((width - gaps) * layer * 0.85))
        .clamp(8., c.float("printable_height").unwrap_or(250.).max(8.));

    let area = c.points("printable_area");
    let bed: Option<[f64; 2]> = (!area.is_empty())
        .then(|| std::array::from_fn(|a| area.iter().map(|p| p[a]).fold(f64::NEG_INFINITY, f64::max)));
    let q = |v: f64| (v * 10.).round() as i64;
    let [bed_x, bed_y] = bed.map_or([0; 2], |b| b.map(q));
    let key = [
        n as i64,
        q(width),
        q(layer),
        q(height),
        q(p.min[belt]),
        q(p.max[belt]),
        q(p.min[lateral]),
        q(p.top),
        axis as i64,
        (theta * 10000.).round() as i64,
        q(p.max[lateral]),
        q(p.origin[0]),
        q(p.origin[1]),
        bed_x,
        bed_y,
    ];

    // The slices lean, so the bar starts before the parts and ends after their tops, but on the plate.
    let ramp = height / sin;
    let mut end = p.max[belt] + 5. + ramp + p.top * cot;
    if let Some(bed) = bed {
        end = end.min(p.origin[belt] + bed[belt] - 1.);
    }
    let start = p.origin[belt].max((p.min[belt] - ramp).min(end - 10.));
    let length = (end - start).max(10.);
    let mut center = [0.; 2];
    center[belt] = 0.5 * (start + (start + length));
    center[lateral] = match bed {
        Some(bed) => p.origin[lateral] + bed[lateral] - 1. - 0.5 * width,
        None => p.max[lateral] + 5. + 0.5 * width,
    };
    Plan { key, bars, bar_width: (width - gaps) / bars as f64, length, height, center, belt_is_y: belt == 1 }
}

impl Plan {
    /// Separate bars, one per filament change of a layer: the slicer gives each change an island of its own.
    fn object(&self) -> Result<ModelObject, String> {
        let mut mesh = orca_mesh::IndexedTriangleSet::default();
        for i in 0..self.bars {
            let at = (i as f64 * (self.bar_width + GAP)) as f32;
            let (size, offset) = if self.belt_is_y {
                ([self.bar_width, self.length], [at, 0., 0.])
            } else {
                ([self.length, self.bar_width], [0., at, 0.])
            };
            let mut bar = orca_mesh::its_make_cube(size[0], size[1], self.height);
            bar.translate(offset);
            mesh.merge(&bar);
        }
        let name = "Belt Purge Tower";
        let mut o = ModelObject { name: name.into(), ..Default::default() };
        o.add_volume(mesh, ModelVolumeType::ModelPart).name = name.into();
        o.add_instance(Default::default());
        for (key, value) in [("belt_purge_tower_object", true), ("flush_into_objects", true)] {
            o.config.insert(key, Value::Bool(value));
        }
        for key in ["enable_support", "precise_z_height"] {
            o.config.insert(key, Value::Bool(false));
        }
        for (key, value) in [("extruder", 1), ("wall_loops", 1), ("top_shell_layers", 0), ("bottom_shell_layers", 0)] {
            o.config.insert(key, Value::Int(value));
        }
        let mut ctx = orca_config::SubstitutionContext::new(orca_config::SubstitutionRule::Disable);
        for (key, value) in [
            ("sparse_infill_density", "100%"),
            ("sparse_infill_pattern", "rectilinear"),
            ("brim_type", "no_brim"),
            ("seam_slope_type", "none"),
        ] {
            o.config.set_deserialize(key, value, &mut ctx).map_err(|e| e.to_string())?;
        }
        o.ensure_on_bed(false);
        let [x, y, _] = o.bounding_box_exact().center();
        o.translate_instances([self.center[0] - x, self.center[1] - y, 0.]);
        let instance = &mut o.instances[0];
        instance.assemble = Some((instance.transform, [0.; 3]));
        Ok(o)
    }
}

impl Scene {
    fn purge_parts(&self, plate: usize) -> Option<Parts> {
        let list = &self.plates.plates[plate];
        let (mut parts, mut any) = (Parts { origin: [list.origin[0], list.origin[1]], ..Default::default() }, false);
        (parts.min, parts.max) = ([f64::MAX; 2], [-f64::MAX; 2]);
        for (i, o) in self.model.objects.iter().enumerate().filter(|(_, o)| !is_prism(o)) {
            let mut here = false;
            for (k, instance) in o.instances.iter().enumerate() {
                if !list.contain_instance_totally((i, k)) {
                    continue;
                }
                here = true;
                let bb = o.instance_bounding_box(instance, false);
                for a in 0..2 {
                    parts.min[a] = parts.min[a].min(bb.min[a]);
                    parts.max[a] = parts.max[a].max(bb.max[a]);
                }
                parts.top = parts.top.max(bb.max[2]);
            }
            if here {
                any = true;
                let own = o.config.int("extruder").filter(|e| *e > 0).unwrap_or(1);
                let used = o.volumes.iter().flat_map(|v| v.get_extruders(&o.config));
                parts.filaments.extend(used.map(|e| if e > 0 { e } else { own }));
            }
        }
        let c = &self.config;
        let mixed = c.bools("filament_is_mixed").unwrap_or_default();
        if mixer::has_any_mixed_filament(mixed) {
            // Such a slot prints with the filaments that it is made of.
            let ids: Vec<_> = parts.filaments.iter().filter(|f| **f > 0).map(|f| *f as u32 - 1).collect();
            let components = c.strings("filament_mixed_components").unwrap_or_default();
            parts.filaments =
                mixer::expand_mixed_filaments(&ids, mixed, components).into_iter().map(|f| f as i32 + 1).collect();
        }
        (any && parts.filaments.len() > 1).then_some(parts)
    }

    /// `ensure_belt_purge_tower`. Says whether a bar was added, replaced or removed.
    pub fn sync_purge_tower(&mut self) -> Result<bool, String> {
        let c = &self.config;
        let belt = c.bool("belt_printer") == Some(true);
        if !belt && !self.model.objects.iter().any(is_prism) {
            self.purge.clear();
            return Ok(false);
        }
        let wanted = belt
            && c.bool("enable_belt_purge_tower") == Some(true)
            && c.enumeration("print_sequence") != Some(PrintSequence::ByObject);
        let count = self.plates.plates.len();
        self.purge.resize(count, None);
        let prisms: Vec<_> = (0..self.model.objects.len())
            .filter(|&i| is_prism(&self.model.objects[i]))
            .map(|i| (i, self.plates.find_instance((i, 0))))
            .collect();
        let mut remove: BTreeSet<_> = prisms.iter().filter(|(_, plate)| plate.is_none()).map(|(i, _)| *i).collect();
        let mut create = vec![];
        for plate in 0..count {
            let next = wanted.then(|| self.purge_parts(plate)).flatten().map(|parts| plan(&self.config, &parts));
            let here: Vec<_> = prisms.iter().filter(|(_, p)| *p == Some(plate)).map(|(i, _)| *i).collect();
            let key = next.as_ref().map(|p| p.key);
            if key.is_some()
                && key == self.purge[plate]
                && let [i] = here[..]
                && self.model.objects[i].instances.len() == 1
            {
                continue;
            }
            self.purge[plate] = key;
            remove.extend(here);
            create.extend(next);
        }
        if remove.is_empty() && create.is_empty() {
            return Ok(false);
        }
        for &i in remove.iter().rev() {
            self.model.objects.remove(i);
        }
        self.selected = (self.selected.difference(&remove)).map(|i| i - remove.range(..i).count()).collect();
        for plan in create {
            self.model.objects.push(plan.object()?);
        }
        self.plates.reload_all_objects(&self.model)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Editor;
    use std::path::Path;

    /// `oracle/gui/belt_tower.py` writes the cases. BELT_TOWER_CASES names a file with more of them.
    #[test]
    #[cfg_attr(
        not(all(target_os = "linux", target_env = "gnu")),
        ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
    )]
    fn sizes_match_reference() {
        let more = std::env::var("BELT_TOWER_CASES").map(|p| std::fs::read_to_string(p).unwrap());
        let mut count = 0;
        for line in more.unwrap_or_else(|_| include_str!("belt_tower.jsonl").into()).lines() {
            let case: serde_json::Value = serde_json::from_str(line).unwrap();
            let list = |v: &serde_json::Value| -> Vec<f64> { serde_json::from_value(v.clone()).unwrap() };
            let mut c = DynamicConfig::full_print_config();
            for (key, v) in case["config"].as_object().unwrap() {
                let v = list(v);
                let value = match &key[..] {
                    "belt_slice_rotation" => Value::Enum(v[0] as i32),
                    "purge_in_prime_tower" | "single_extruder_multi_material" => Value::Bool(v[0] != 0.),
                    "printable_area" => Value::Points(v.chunks(2).map(|p| [p[0], p[1]]).collect()),
                    "nozzle_diameter" | "flush_volumes_matrix" | "flush_multiplier" => Value::Floats(v),
                    _ => Value::Float(v[0]),
                };
                c.set(key, value).unwrap();
            }
            let pair = |key: &str| -> [f64; 2] { list(&case[key]).try_into().unwrap() };
            let parts = Parts {
                filaments: list(&case["filaments"]).into_iter().map(|f| f as i32).collect(),
                min: pair("min"),
                max: pair("max"),
                top: case["top"].as_f64().unwrap(),
                origin: pair("origin"),
            };
            let p = plan(&c, &parts);
            assert_eq!(p.key.map(|k| k as f64).to_vec(), list(&case["key"]), "{line}");
            assert_eq!(p.bars as u64, case["bars"].as_u64().unwrap(), "{line}");
            assert_eq!(vec![p.bar_width, p.length, p.height], list(&case["size"]), "{line}");
            assert_eq!(p.center, pair("center"), "{line}");
            count += 1;
        }
        assert!(count >= 100);
    }

    fn belt() -> Editor {
        let mut e = Editor::default();
        e.edit(|s| {
            s.config
                .set("printable_area", Value::Points(vec![[0., 0.], [250., 0.], [250., 1000.], [0., 1000.]]))
                .unwrap();
            for key in ["belt_printer", "enable_belt_purge_tower"] {
                s.config.set(key, Value::Bool(true)).unwrap();
            }
            s.refresh_bed()
        })
        .unwrap();
        for _ in 0..2 {
            e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        }
        e
    }
    fn bars(e: &Editor) -> Vec<usize> {
        (0..e.scene.model.objects.len()).filter(|&i| is_prism(&e.scene.model.objects[i])).collect()
    }

    #[test]
    fn bar_follows_parts_and_settings() {
        let mut e = belt();
        assert!(bars(&e).is_empty());
        let second = |s: &mut Scene, n| {
            s.model.objects[1].config.insert("extruder", Value::Int(n));
            Ok(())
        };
        e.edit(|s| second(s, 2)).unwrap();
        assert_eq!(bars(&e), [2]);
        assert_eq!(e.scene.selected, [1].into());
        let bar = |e: &Editor| e.scene.model.objects[bars(e)[0]].bounding_box_exact();
        let first = bar(&e);
        assert_eq!(first.max[0], 249.);
        assert_eq!(first.min[2], 0.);
        assert_eq!(e.scene.plates.find_instance((2, 0)), Some(0));
        // It stays the same object while nothing that it depends on changes.
        let id = e.scene.model.objects[2].id;
        e.edit(|s| {
            s.model.objects[0].name = "other".into();
            Ok(())
        })
        .unwrap();
        assert_eq!(e.scene.model.objects[2].id, id);
        // While a part is dragged the bar waits.
        e.transform(crate::scene::Tool::Move, 1, 0.01, true).unwrap();
        e.transform(crate::scene::Tool::Move, 1, 300., true).unwrap();
        assert_eq!(bar(&e), first);
        e.end_drag();
        assert!(bar(&e).max[1] > first.max[1] + 200.);
        e.command("undo").unwrap();
        assert_eq!(bar(&e), first);
        // A part that comes after the bar takes its place, and stays selected.
        e.load(Path::new("../../oracle/export/cases/s3913_29/20mm_cube.obj")).unwrap();
        e.edit(|s| {
            s.model.objects.last_mut().unwrap().config.insert("extruder", Value::Int(3));
            Ok(())
        })
        .unwrap();
        assert_eq!(bars(&e), [3]);
        assert_eq!(e.scene.selected, [2].into());
        // The parts leave its strip free, and it keeps up with them.
        e.command("arrange").unwrap();
        let bar = e.scene.model.objects[3].bounding_box_exact();
        for o in &e.scene.model.objects[..3] {
            let part = o.bounding_box_exact();
            assert!(part.max[0] < bar.min[0], "{part:?} {bar:?}");
            assert!(part.min[1] >= 4., "{part:?}");
        }
        e.edit(|s| s.config.set("enable_belt_purge_tower", Value::Bool(false)).map_err(|e| e.to_string())).unwrap();
        assert!(bars(&e).is_empty());
    }

    #[test]
    fn mixed_slot_counts_as_its_components() {
        let mut e = belt();
        e.edit(|s| {
            s.config.insert("filament_is_mixed", Value::Bools(vec![0, 0, 1]));
            let parts = ["", "", "1,2"].map(String::from).to_vec();
            s.config.insert("filament_mixed_components", Value::Strings(parts));
            s.model.objects[1].config.insert("extruder", Value::Int(3));
            Ok(())
        })
        .unwrap();
        assert_eq!(e.scene.purge[0].unwrap()[0], 2);
    }
}
