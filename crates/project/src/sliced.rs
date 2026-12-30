//! What a project tells about the G-code in it: `Metadata/slice_info.config` and what belongs to it.
use super::*;
use orca_config::cxx::format_g;
use orca_config::enums::{ConfigEnum, GCodeFlavor, NozzleVolumeType, TimelapseType};
use save::{SLICE, XML, escape};

/// The G-code of a plate and what its slicing found out.
#[derive(Debug, Default)]
pub struct Sliced {
    /// The numbers of objects on the plate that were left out.
    pub left_out: Vec<usize>,
    pub gcode: Vec<u8>,
    /// Statistics as JSON.
    pub statistics: Option<String>,
    /// The size of everything on the first layer as JSON.
    pub first_layer: String,
    /// The printing time in seconds.
    pub time: i32,
    pub weight: f64,
    pub first_layer_time: f32,
    pub support_used: bool,
    pub objects_labeled: bool,
    pub is_bbl_printer: bool,
    /// For each filament the nozzles that cannot print it, one bit each.
    pub limits: Vec<u64>,
    pub filaments: Vec<UsedFilament>,
    /// The mixed filaments, which other ones print.
    pub mixed: Vec<usize>,
    pub warnings: Vec<Warning>,
    /// Sets of filaments and the ranges of layers that print with them.
    pub layers: Vec<(Vec<u32>, Vec<[usize; 2]>)>,
    /// The filament and nozzle after each change.
    pub changes: Vec<[u32; 2]>,
    /// The extruder of each filament, also of those without use.
    pub extruders: Vec<i32>,
    /// The nozzles in use.
    pub nozzles: Vec<UsedNozzle>,
    /// Whether filaments change their nozzles between layers.
    pub moves: bool,
}
#[derive(Clone, Debug)]
pub struct UsedNozzle {
    /// Counted from 0, as the extruder.
    pub id: usize,
    pub extruder: usize,
    pub diameter: f64,
    pub volume: NozzleVolumeType,
}
impl UsedNozzle {
    fn volume_name(&self) -> &'static str {
        NozzleVolumeType::MAP.name(self.volume.to_i32()).unwrap_or_default()
    }
}
#[derive(Debug)]
pub struct UsedFilament {
    /// Counted from 0.
    pub id: usize,
    pub nozzle: UsedNozzle,
    /// All nozzles that print it, counted from 0.
    pub nozzles: Vec<usize>,
    pub meters: f32,
    pub grams: f32,
    pub for_object: bool,
    pub for_support: bool,
}
#[derive(Debug)]
pub struct Warning {
    pub message: String,
    pub level: u8,
    pub code: String,
}

fn joined<T: ToString>(list: &[T], separator: &str) -> String {
    list.iter().map(ToString::to_string).collect::<Vec<_>>().join(separator)
}

/// `sanitize_object_label`
fn label(name: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for ch in name.chars() {
        let bad = " !@#$%^&*()=+[]{};:\",'".contains(ch);
        if !bad || !inside {
            out.push(if bad { '_' } else { ch });
        }
        inside = bad;
    }
    let out = out.strip_prefix('_').unwrap_or(&out);
    out.strip_suffix('_').unwrap_or(out).into()
}

impl Project {
    pub(crate) fn identify(&self, object: usize, instance: usize, loaded: bool) -> Option<usize> {
        let instance = self.model.objects.get(object)?.instances.get(instance)?;
        Some(instance.loaded_id.filter(|_| loaded).unwrap_or(instance.id.0))
    }

    /// `_add_slice_info_config_file_to_archive`
    pub(crate) fn slice_info_text(&self, loaded: bool) -> String {
        let mut out = SLICE.trim_end().trim_end_matches("</config>").to_string();
        for (index, plate) in self.plates.iter().enumerate() {
            if let Some(sliced) = &plate.sliced {
                self.describe(&mut out, index, plate, sliced, loaded);
            }
        }
        debug_assert!(out.starts_with(XML));
        out + "</config>\n"
    }

    fn describe(&self, out: &mut String, index: usize, plate: &Plate, sliced: &Sliced, loaded: bool) {
        let c = &self.config;
        let numbers = |key: &str| c.enums(key).unwrap_or_default().to_vec();
        let volumes = numbers("nozzle_volume_type");
        let maps: Vec<i32> = match plate.settings.get("filament_maps") {
            Some(text) if !text.is_empty() => text.split(' ').filter_map(|n| n.parse().ok()).collect(),
            _ => c.ints("filament_map").unwrap_or_default().to_vec(),
        };
        let flag = |key: &str| c.bool(key).unwrap_or(false).to_string();
        let skipped = sliced.warnings.iter().any(|w| w.message == "not_generate_timelapse");
        let timelapse = if skipped { -1 } else { c.enumeration("timelapse_type").map_or(0, TimelapseType::to_i32) };
        *out += "  <plate>\n";
        for (key, value) in [
            ("index", (index + 1).to_string()),
            ("extruder_type", joined(&numbers("extruder_type"), " ")),
            ("nozzle_volume_type", joined(&volumes, " ")),
            ("printer_model_id", String::new()),
            ("nozzle_diameters", c.get("nozzle_diameter").and_then(|o| o.serialize().ok()).unwrap_or_default()),
            ("timelapse_type", timelapse.to_string()),
            ("prediction", sliced.time.to_string()),
            ("weight", if sliced.weight == 0. { String::new() } else { format!("{:.2}", sliced.weight) }),
            ("first_layer_time", format!("{:.6}", sliced.first_layer_time)),
            ("outside", "false".into()),
            ("support_used", sliced.support_used.to_string()),
            ("label_object_enabled", sliced.objects_labeled.to_string()),
            ("enable_filament_dynamic_map", sliced.moves.to_string()),
            ("has_filament_switcher", flag("has_filament_switcher")),
            ("filament_maps", joined(&maps, " ")),
            ("limit_filament_maps", joined(&sliced.limits, " ")),
        ] {
            if key != "limit_filament_maps" || !value.is_empty() {
                *out += &format!("    <metadata key=\"{key}\" value=\"{value}\"/>\n");
            }
        }
        self.name_objects(out, plate, sliced, loaded);

        let texts = |key: &str, i: usize| {
            let list = c.strings(key).unwrap_or_default();
            list.get(i).or(list.first()).cloned()
        };
        for f in &sliced.filaments {
            *out += &format!(
                "    <filament id=\"{}\" tray_info_idx=\"{}\" type=\"{}\" color=\"{}\" used_m=\"{:.2}\" used_g=\"{:.2}\" \
                 group_id=\"{}\" nozzle_diameter=\"{:.2}\" volume_type=\"{}\" used_for_object=\"{}\" \
                 used_for_support=\"{}\"/>\n",
                f.id + 1,
                texts("filament_ids", f.id).unwrap_or_default(),
                c.get_filament_type(f.id).0,
                texts("filament_colour", f.id).unwrap_or_else(|| "#FFFFFF".into()),
                f.meters,
                f.grams,
                joined(&f.nozzles, ","),
                f.nozzle.diameter,
                f.nozzle.volume_name(),
                f.for_object,
                f.for_support
            );
        }
        for &i in &sliced.mixed {
            let own = |key: &str| c.strings(key).and_then(|list| list.get(i)).map_or("", String::as_str);
            *out += &format!(
                "    <mixed_filament id=\"{}\" type=\"{}\" color=\"{}\" components=\"{}\"/>\n",
                i + 1,
                own("filament_type"),
                own("filament_colour"),
                own("filament_mixed_components")
            );
        }
        for w in &sliced.warnings {
            let Warning { message, level, code } = w;
            *out += &format!("    <warning msg=\"{message}\" level=\"{level}\" error_code =\"{code}\"  />\n");
        }
        for nozzle in &sliced.nozzles {
            *out += &format!(
                "    <nozzle id=\"{}\" extruder_id=\"{}\" nozzle_diameter=\"{}\" volume_type=\"{}\"/>\n",
                nozzle.id,
                nozzle.extruder + 1,
                format_g(nozzle.diameter, 6),
                nozzle.volume_name()
            );
        }
        if !sliced.layers.is_empty() {
            *out += "    <layer_filament_lists>\n";
            for (filaments, ranges) in &sliced.layers {
                let ranges: Vec<_> = ranges.iter().map(|r| joined(r, " ")).collect();
                *out += &format!(
                    "      <layer_filament_list filament_list=\"{}\" layer_ranges=\"{}\" />\n",
                    joined(filaments, " "),
                    ranges.join(",")
                );
            }
            *out += "    </layer_filament_lists>\n";
        }
        *out += "  </plate>\n";
    }

    fn name_objects(&self, out: &mut String, plate: &Plate, sliced: &Sliced, loaded: bool) {
        let labeling =
            [GCodeFlavor::Klipper, GCodeFlavor::MarlinLegacy, GCodeFlavor::MarlinFirmware, GCodeFlavor::RepRapFirmware];
        let as_in_gcode =
            !sliced.is_bbl_printer && self.config.enumeration("gcode_flavor").is_some_and(|f| labeling.contains(&f));
        let (mut number, mut copy, mut last) = (0, 0, None);
        for &(o, i) in &plate.objects_and_instances {
            let Some(id) = self.identify(o, i, loaded) else { continue };
            match last {
                Some(last) if last == o => copy += 1,
                Some(_) => (number, copy) = (number + 1, 0),
                None => {}
            }
            last = Some(o);
            let mut name = self.model.objects[o].name.clone();
            if as_in_gcode {
                name = label(&format!("{}_id_{number}_copy_{copy}", label(&name)));
            }
            let skipped = sliced.left_out.contains(&id);
            *out += &format!("    <object identify_id=\"{id}\" name=\"{}\" skipped=\"{skipped}\" />\n", escape(&name));
        }
    }

    /// `_add_filament_sequence_file_to_archive`
    pub(crate) fn sequence_text(&self) -> String {
        let plates = self.plates.iter().enumerate().map(|(i, plate)| {
            let (changes, extruders) =
                plate.sliced.as_ref().map_or((&[][..], &[][..]), |s| (&s.changes[..], &s.extruders[..]));
            let filaments: Vec<_> = changes.iter().map(|c| c[0] + 1).collect();
            let own: Vec<_> = changes.iter().map(|c| c[1]).collect();
            let list = [joined(&own, ","), joined(extruders, ","), joined(&filaments, ",")];
            let [own, best, filaments] = list;
            let text = if plate.sliced.as_ref().is_some_and(|s| s.moves) {
                format!(
                    r#"{{"filament_sequence":[{filaments}],"nozzle_sequence":[{own}],"optimal_assignment":[{best}]}}"#
                )
            } else {
                format!(r#"{{"nozzle_sequence":[{own}],"optimal_assignment":[{best}],"sequence":[{filaments}]}}"#)
            };
            (format!("plate_{}", i + 1), text)
        });
        // JSON sorts the names, so the tenth plate comes before the second.
        let sorted: BTreeMap<_, _> = plates.collect();
        let list: Vec<_> = sorted.into_iter().map(|(name, text)| format!(r#""{name}":{text}"#)).collect();
        format!("{{{}}}", list.join(","))
    }
}

/// PartSkipDialog reads the object IDs and names from the sliced plate's
/// slice_info.config. The pick image encodes those same IDs in RGB.
pub struct SkipPlate {
    pub labeled: bool,
    pub objects: BTreeMap<i32, String>,
    pub pick: Option<Vec<u8>>,
    pub top: Option<Vec<u8>>,
}

pub fn read_skip_plate(path: &Path, plate: i32) -> Result<SkipPlate> {
    let pick = format!("Metadata/pick_{plate}.png");
    let top = format!("Metadata/top_{plate}.png");
    let info = "Metadata/slice_info.config";
    let mut parts = read_parts(path, |name| name == info || name == pick || name == top)?;
    let document = xml(parts.get(info).ok_or_else(bad)?)?;
    let plate = children(document.root_element(), "plate")
        .find(|node| {
            children(*node, "metadata").any(|m| attr(m, "key") == "index" && attr(m, "value").parse() == Ok(plate))
        })
        .ok_or_else(bad)?;
    let labeled =
        children(plate, "metadata").any(|m| attr(m, "key") == "label_object_enabled" && attr(m, "value") == "true");
    let objects = children(plate, "object")
        .map(|node| Ok((attr(node, "identify_id").parse().map_err(|_| bad())?, attr(node, "name").into())))
        .collect::<Result<_>>()?;
    Ok(SkipPlate { labeled, objects, pick: parts.remove(&pick), top: parts.remove(&top) })
}

/// What a sliced plate needs from a printer, from slice_info.config.
#[derive(Debug, Default)]
pub struct PlateNeeds {
    /// The filaments in use, counted from 0, with the numbers of their nozzles.
    pub filaments: Vec<(usize, Vec<usize>)>,
    pub nozzles: Vec<UsedNozzle>,
    /// The extruder of each filament of the project, counted from 1.
    pub filament_maps: Vec<i32>,
    /// Whether filaments change their nozzles between layers.
    pub moves: bool,
    /// The error code when the G-code has no timelapse.
    pub no_timelapse: Option<String>,
    /// In plate order, including compatibility entries for older firmware.
    pub warning_messages: Vec<String>,
}

pub fn read_plate_needs(path: &Path, plate: usize) -> Result<PlateNeeds> {
    let info = "Metadata/slice_info.config";
    let parts = read_parts(path, |name| name == info)?;
    let document = xml(parts.get(info).ok_or_else(bad)?)?;
    let value =
        |node, key| children(node, "metadata").find(|m| attr(*m, "key") == key).map_or("", |m| attr(m, "value"));
    let plate = children(document.root_element(), "plate")
        .find(|node| value(*node, "index").parse() == Ok(plate))
        .ok_or_else(bad)?;
    let below = |n: i32| usize::try_from(n - 1).map_err(|_| bad());
    Ok(PlateNeeds {
        filaments: children(plate, "filament")
            .map(|f| Ok((below(integer(f, "id"))?, attr(f, "group_id").split(',').flat_map(str::parse).collect())))
            .collect::<Result<_>>()?,
        nozzles: children(plate, "nozzle")
            .map(|n| {
                Ok(UsedNozzle {
                    id: attr(n, "id").parse().map_err(|_| bad())?,
                    extruder: below(integer(n, "extruder_id"))?,
                    diameter: decimal(attr(n, "nozzle_diameter")),
                    volume: NozzleVolumeType::MAP
                        .value(attr(n, "volume_type"))
                        .and_then(NozzleVolumeType::from_i32)
                        .ok_or_else(bad)?,
                })
            })
            .collect::<Result<_>>()?,
        filament_maps: value(plate, "filament_maps").split(' ').flat_map(str::parse).collect(),
        moves: value(plate, "enable_filament_dynamic_map") == "true",
        warning_messages: children(plate, "warning").map(|w| attr(w, "msg").to_owned()).collect(),
        no_timelapse: children(plate, "warning")
            .filter(|w| attr(*w, "msg") == "not_generate_timelapse")
            .last()
            .map(|w| attr(w, "error_code").into()),
    })
}
