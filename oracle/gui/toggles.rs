//! Feed the same randomized inputs as toggles.cpp through native GUI logic.
#[path = "../../crates/gui/src/rules.rs"]
mod rules;
use orca_config::{DynamicConfig, Value};
use std::io::{self, BufRead};
fn main() {
    let mut lines = io::stdin().lock().lines().map(Result::unwrap);
    let header = lines.next().unwrap();
    let keys = header.split_whitespace().take_while(|k| *k != "-").collect::<Vec<_>>();
    let mut c = DynamicConfig::full_print_config();
    for row in lines {
        let mut it = row.split_whitespace().map(|n| n.parse::<f64>().unwrap());
        let [global, bambu, wrapping] = std::array::from_fn(|_| it.next().unwrap() != 0.);
        for (k, v) in keys.iter().zip(it) {
            let opt = c.get_mut(k).unwrap_or_else(|| panic!("missing {k}"));
            match &mut opt.value {
                Value::Bool(x) => *x = v != 0.,
                Value::Float(x) | Value::Percent(x) => *x = v,
                Value::Enum(x) | Value::Int(x) => *x = v as i32,
                Value::String(x) => *x = if v == 0. { String::new() } else { "x".into() },
                Value::Floats(x) | Value::Percents(x) => *x = vec![v],
                Value::Bools(x) => *x = vec![v as u8],
                Value::FloatOrPercent(x) => x.value = v,
                Value::FloatsOrPercents(x) => x[0].value = v,
                x => panic!("{k} {x:?}"),
            }
        }
        let mut r = rules::process(&c, 0, global, bambu, wrapping);
        let mut result = String::new();
        for key in r.disabled.keys() {
            result.push_str(&format!("F{key}={} ", r.enabled(key) as u8));
        }
        for key in r.hidden.keys() {
            result.push_str(&format!("L{key}={} ", r.visible(key) as u8));
        }
        r.corrections.sort_by_key(|x| x.0);
        for (k, v) in r.corrections {
            c.insert(k, v);
            result.push_str(&format!("V{k}={} ", rules::number(&c, k, 0)));
        }
        println!("{result}");
    }
}
