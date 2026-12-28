//! Replay oracle/config/rules.cpp requests.
use orca_config::{DynamicConfig, bed::*, keys::PRINTER_OPTIONS_WITH_VARIANT_2, mixer::*, variants::*};
use orca_config::{
    enums::{ExtruderType, NozzleVolumeType},
    static_config::{FullPrintConfig, StaticConfig},
};
use serde_json::{Value, json};
use std::io::{self, BufRead};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn load(values: &Value) -> Result<DynamicConfig> {
    let mut c = DynamicConfig::default();
    for (k, v) in values.as_object().unwrap() {
        if k == "filament_id" {
            c.insert(k, orca_config::Value::Strings(vec![]));
        }
        if !c.get_or_create(k).ok_or(k.as_str())?.deserialize(v.as_str().unwrap(), false)? {
            return Err(k.clone().into());
        }
    }
    Ok(c)
}
pub fn run(r: &Value) -> Result<Value> {
    let mut c = load(&r["values"])?;
    let mut out = json!({});
    let text = |k: &str| r[k].as_str().unwrap();
    let n = |k: &str| r[k].as_u64().unwrap() as usize;
    let list = |k: &str| serde_json::from_value::<Vec<String>>(r[k].clone()).unwrap();
    let action = text("action");
    match action {
        "normalize" => c.normalize_fdm(n("used") as i32),
        "stages" => {
            c.normalize_fdm_1();
            out["changes"] = json!(c.normalize_fdm_2(n("objects") as i32, n("used") as i32))
        }
        "sla" => c.handle_legacy_sla(),
        "resize" => {
            c.set_num_extruders(n("n"))?;
            c.set_num_filaments(n("m"))
        }
        "validate" => out["errors"] = json!(c.validate(r["cli"].as_bool().unwrap())),
        "inspect" => {
            let (t, d) = c.get_filament_type(n("id"));
            let (support, count) = c.support_different_extruders();
            out = json!({
                "type":t,"display":d,"support":support,"count":count,
                "different":c.is_using_different_extruders(),"multi":c.has_multi_variant_filament(),
                "distance":format!("{:x}",c.min_object_distance().to_bits()),
                "skirt":format!("{:x}",c.get_real_skirt_dist().to_bits()),"xl":c.is_xl_printer()
            });
        }
        "bed" => {
            let s = text("text");
            out["valid"] = json!(is_valid_bed_exclude_volumes_string(s, r["height"].as_f64().unwrap()));
            out["syntax"] = json!(is_bed_exclusion_volume_syntax(s));
            c.append_bed_exclude_volumes(s);
            out["mode"] = json!(c.active_bed_exclude_volume_mode() as i32);
            out["regions"] = json!(
                c.get_bed_excluded_regions()
                    .iter()
                    .map(|v| json!([
                        v.polygon,
                        format!("{:x}", v.z_min.to_bits()),
                        format!("{:x}", v.z_max.to_bits()),
                        v.has_z_range,
                        v.collision
                    ]))
                    .collect::<Vec<_>>()
            )
        }
        "device" => {
            let a = load(&r["a"])?;
            let b = load(&r["b"])?;
            c.set_filament_dev_options(&[&a, &b], &[])?;
            out["ams"] = json!(save_extruder_ams_count_to_string(&get_extruder_ams_count(&list("ams"))?));
            out["stats"] = json!(save_extruder_nozzle_stats_to_string(&get_extruder_nozzle_stats(&list("stats"))));
            out["supported"] = json!(
                c.get_extruder_supported_nozzle_volume_types(0).into_iter().map(|v| v as i32).collect::<Vec<_>>()
            );
            out["volume"] = json!(convert_to_nvt_type(text("variant")) as i32);
            let ids = serde_json::from_value::<Vec<i32>>(r["ids"].clone())?;
            out["base"] = json!(get_config_index_base(
                NozzleVolumeType::HighFlow,
                ExtruderType::DirectDrive,
                1,
                &list("variants"),
                &ids
            ));
            out["index"] = json!(
                c.get_index_for_extruder(2, MACHINE, ExtruderType::DirectDrive, NozzleVolumeType::Hybrid, 2)
                    .map_or(-1, |v| v as i32)
            );
            let mut cfg = orca_config::static_config::PrintConfig::default();
            cfg.apply(&c)?;
            out["diameter"] = json!(format!("{:x}", cfg.nozzle_diameter_for_filament(1, true).unwrap().to_bits()));
            out["map"] = json!(effective_physical_extruder_map(Some(&cfg.filament_map), 2));
        }
        "override" => {
            let old = load(&r["old"])?;
            let key = text("key");
            let indices = serde_json::from_value::<Vec<i32>>(r["indices"].clone())?;
            if let Some(v) = compute_filament_override_value(
                key,
                old.get(key).unwrap(),
                c.get(key).unwrap(),
                c.get(&format!("filament_{key}")).unwrap(),
                &c,
                &indices,
            )? {
                out["override"] = json!(v.serialize()?);
            }
        }
        "metadata" => {
            c.ensure_filament_variant_columns(n("n"));
            normalize_filament_values(&mut c)?;
            c.resize_mixed_filament_metadata(n("n"), n("m"));
        }
        "static" => {
            let mut full = FullPrintConfig::default();
            let indices = serde_json::from_value::<Vec<i32>>(r["indices"].clone())?;
            update_static_print_config_from_dynamic(&mut full, &c, &indices, PROCESS.keys, 1)?;
            for k in c.keys() {
                out["static"][k] = json!(full.option(k).unwrap().serialize()?)
            }
        }
        "mix" => {
            let curve = parse_gradient_curve(text("text"));
            let t = r["t"].as_f64().unwrap();
            out["curve"] = json!(serialize_gradient_curve(&curve));
            out["sample"] = json!(format!("{:x}", sample_gradient_curve(&curve, t).to_bits()));
            out["components"] = json!(parse_mixed_components(text("components")));
            let flags = [0, 0, 1];
            let mut components = [String::new(), String::new(), text("components").to_owned()];
            out["integrity"] = json!(check_mixed_filament_integrity(&flags, &components, 2));
            out["types"] =
                json!(check_mixed_filament_type_consistency(&flags, &components, &["PLA".into(), "PETG".into()]));
            out["expanded"] = json!(expand_mixed_filaments(&[2, 0, 3], &flags, &components));
            remap_mixed_components_on_delete(&flags, &mut components, 1);
            out["remapped"] = json!(components);
            out["formatted"] = json!(format_mixed_ratios(&serde_json::from_value::<Vec<i32>>(r["weights"].clone())?));
            let ratios = parse_mixed_ratios(text("ratios"), n("n"));
            if !ratios.is_empty() {
                out["ratios"] = json!(ratios.iter().map(|v| format!("{:x}", v.to_bits())).collect::<Vec<_>>())
            }
            out["linear"] = json!(
                filament_mixer_lerp_linear_float([0.13, 0.8, 1.], [0.9, 0.1, 0.05], t as f32)
                    .map(|v| format!("{:x}", v.to_bits()))
            );
            out["blend"] = json!(blend_color(text("a"), text("b"), t as f32));
            out["multi"] =
                json!(blend_color_multi(&list("colors"), &serde_json::from_value::<Vec<i32>>(r["weights"].clone())?));
        }
        "restore" => {
            let mut src = load(&r["new"])?;
            let o = src.get_mut("nozzle_diameter").unwrap();
            c.get_mut("nozzle_diameter").unwrap().set_with_restore_2(
                o,
                &serde_json::from_value::<Vec<i32>>(r["indices"].clone())?,
                n("start"),
                n("len"),
                true,
            )?;
            out["source"] = json!(o.serialize()?)
        }
        _ => {
            let other = load(&r["new"])?;
            let names = list("names");
            let (_, count) = other.support_different_extruders();
            let (total, volumes) = other.get_extruder_nozzle_volume_count(count);
            let columns = Columns { pairs: PRINTER_OPTIONS_WITH_VARIANT_2, ..PROCESS };
            match action {
                "single" => c.update_values_from_single_to_multi(&other, PROCESS)?,
                "multi" => c.update_values_from_multi_to_multi(&other, PROCESS, &names)?,
                "object" => c.update_values_from_multi_to_multi_2(&list("old"), &names, &other, PROCESS.keys)?,
                "base" => {
                    let keys = c.keys().map(str::to_owned).collect::<Vec<_>>();
                    let diff = list("diff");
                    c.update_non_diff_values_to_base_config(
                        &other,
                        &keys.iter().map(String::as_str).collect::<Vec<_>>(),
                        &diff.iter().map(String::as_str).collect::<Vec<_>>(),
                        columns,
                    )?
                }
                "child" => c.update_diff_values_to_child_config(&other, columns)?,
                "printer" => {
                    out["indices"] =
                        json!(c.update_values_to_printer_extruders(&other, PROCESS, &volumes, total, None)?)
                }
                "filaments" => {
                    c.update_values_to_printer_extruders_for_multiple_filaments(&other, FILAMENT, count, total)?
                }
                "slots" => {
                    out["indices"] = json!(c.update_filament_config_values_for_multiple_extruders(
                        &other,
                        FILAMENT,
                        count,
                        total,
                        &std::collections::BTreeMap::from([(
                            0,
                            vec![
                                FilamentVariantUse {
                                    drive: ExtruderType::DirectDrive,
                                    volume: NozzleVolumeType::HighFlow,
                                    extruder_id: 1
                                },
                                FilamentVariantUse {
                                    drive: ExtruderType::DirectDrive,
                                    volume: NozzleVolumeType::Standard,
                                    extruder_id: 0
                                }
                            ]
                        )])
                    )?)
                }
                _ => return Err(action.into()),
            }
        }
    }
    for (k, v) in c.iter() {
        use orca_config::Value as OptionValue;
        let bits = |v: f64| format!("{:x}", v.to_bits());
        out["values"][k] = json!(v.serialize()?);
        match &v.value {
            OptionValue::Float(x) | OptionValue::Percent(x) => out["bits"][k] = json!(bits(*x)),
            OptionValue::FloatOrPercent(x) => out["bits"][k] = json!(bits(x.value)),
            OptionValue::Floats(xs) | OptionValue::Percents(xs) if !xs.is_empty() => {
                out["bits"][k] = json!(xs.iter().copied().map(bits).collect::<Vec<_>>())
            }
            OptionValue::FloatsOrPercents(xs) if !xs.is_empty() => {
                out["bits"][k] = json!(xs.iter().map(|x| bits(x.value)).collect::<Vec<_>>())
            }
            OptionValue::Points(xs) if !xs.is_empty() => {
                out["bits"][k] = json!(xs.iter().map(|x| x.map(bits)).collect::<Vec<_>>())
            }
            _ => (),
        }
    }
    Ok(out)
}
#[allow(dead_code)]
fn main() -> Result<()> {
    for line in io::stdin().lock().lines() {
        println!("{}", run(&serde_json::from_str(&line?)?)?)
    }
    Ok(())
}
