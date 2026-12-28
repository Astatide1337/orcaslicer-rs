//! Answers the rows of oracle/config/operations.cpp with the Rust configuration.
use orca_config::{ConfigOption, DynamicConfig, Value, static_config::FullPrintConfig};
use std::io::{self, BufRead};
fn main() {
    println!("keys {} {}", FullPrintConfig::keys().len(), FullPrintConfig::keys()[0]);
    let mut x = ConfigOption::from(Value::Int(1));
    let y = ConfigOption::from(Value::Int(2));
    println!("scalar {} {}", x.apply_override(&y, &[]).unwrap() as u8, x.serialize().unwrap());
    let mut a = DynamicConfig::default();
    let mut b = DynamicConfig::default();
    b.insert("nozzle_diameter", Value::Floats(vec![0.4, 0.6]));
    a.apply_only(&b, ["nozzle_diameter#1"], false).unwrap();
    println!("indexed {} {}", a.abs_value_at("nozzle_diameter", 1).unwrap(), a.equal(&b).len());
    use orca_config::static_config::StaticConfig;
    a.get_or_create("layer_height").unwrap();
    a.get_or_create("filament_self_index").unwrap().deserialize("1,1,2", false).unwrap();
    a.get_or_create("filament_flow_ratio").unwrap().deserialize("1,2", false).unwrap();
    orca_config::variants::normalize_filament_values(&mut a).unwrap();
    println!(
        "variants {} {}",
        a.get("filament_flow_ratio").unwrap().serialize().unwrap(),
        a.abs_value("layer_height").unwrap()
    );
    a.null_nullables().unwrap();
    println!("nil {} {}", a.get("filament_flow_ratio").unwrap().serialize().unwrap(), a.remove_nil_options());
    b.get_mut("nozzle_diameter").unwrap().deserialize("0.8", false).unwrap();
    println!("diff {}", a.diff(&b).len());
    let mut full = FullPrintConfig::default();
    let _ = full.set("layer_height", &ConfigOption::from(Value::Percent(50.0)));
    println!("typed {}", full.option("layer_height").unwrap().serialize().unwrap());
    for row in io::stdin().lock().lines() {
        let nums: Vec<i32> = row.unwrap().split_whitespace().map(|x| x.parse().unwrap()).collect();
        let op = nums[0];
        let opt = |v: &[i32]| ConfigOption { value: Value::Ints(v.to_vec()), nullable: true, enum_map: None };
        let mut dst = opt(&nums[1..5]);
        let mut src = opt(&nums[5..9]);
        let idx = &nums[9..];
        let mut plain = ConfigOption::from(dst.value.clone());
        let mut flag = false;
        let result = match op {
            0 => dst.set(&src),
            1 => dst.set_at(&src, 5, 7),
            2 => dst.append(&src),
            3 => dst.set_from_fronts(&[&src, &y]),
            4 => dst.set_range(&src, 1, 2),
            5 => dst.set_with_restore(&src, idx, 2),
            6 => dst.set_only_diff(&src, idx, 2, false),
            7 => dst.set_to_index(&src, idx, 2),
            8 => dst.set_with_nil(&src, &plain, 2),
            9 => dst.resize(7, None),
            10 => {
                flag = dst.equals(&src).unwrap();
                Ok(())
            }
            11 => {
                flag = plain.overridden_by(&src).unwrap();
                Ok(())
            }
            12 => {
                flag = plain.apply_override(&src, idx).unwrap();
                dst.set(&plain)
            }
            13 => dst.set_range(&src, 3, 2),
            14 => {
                src.clear();
                dst.set_at(&src, 5, 0)
            }
            _ => unreachable!(),
        };
        println!("{} {} {}", op, (flag || result.is_err()) as u8, dst.serialize().unwrap());
    }
}
