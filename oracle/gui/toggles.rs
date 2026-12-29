//! Feed the same randomized inputs as toggles.cpp through native GUI logic.
#[path = "../../crates/gui/src/rules.rs"]
mod rules;
#[path = "../../crates/gui/src/update.rs"]
mod update;
use orca_config::{DynamicConfig, Value};
use std::io::{self, BufRead};
fn main() {
    let mut lines = io::stdin().lock().lines().map(Result::unwrap);
    let header = lines.next().unwrap();
    let keys = header.split_whitespace().take_while(|k| *k != "-").collect::<Vec<_>>();
    let mut c = DynamicConfig::full_print_config();
    for row in lines {
        let mut it = row.split_whitespace().map(|n| n.parse::<f64>().unwrap());
        let [global, bambu, wrapping, expert, yes, dual] = std::array::from_fn(|_| it.next().unwrap() != 0.);
        for (k, v) in keys.iter().zip(it) {
            let opt = c.get_or_create(k).unwrap_or_else(|| panic!("missing {k}"));
            match &mut opt.value {
                Value::Bool(x) => *x = v != 0.,
                Value::Float(x) | Value::Percent(x) => *x = v,
                Value::Enum(x) | Value::Int(x) => *x = v as i32,
                Value::String(x) => *x = if v == 0. { String::new() } else { "x".into() },
                Value::Floats(x) | Value::Percents(x) => *x = vec![v],
                Value::Strings(x) => *x = vec![if v == 0. { String::new() } else { "x".into() }],
                Value::Enums(x) | Value::Ints(x) => *x = vec![v as i32],
                Value::Bools(x) => *x = vec![v as u8],
                Value::FloatOrPercent(x) => {
                    x.value = v;
                    x.percent = false;
                }
                Value::FloatsOrPercents(x) => x[0].value = v,
                x => panic!("{k} {x:?}"),
            }
        }
        if dual {
            c.insert("nozzle_diameter", Value::Floats(vec![0.4, 0.6]));
        }
        c.insert("filament_is_mixed", Value::Bools(vec![0, 1]));
        let mut r = rules::process(&c, 0, global, bambu, wrapping);
        let mut result = String::new();
        for key in r.disabled.keys() {
            result.push_str(&format!("F{key}={} ", r.enabled(key) as u8));
        }
        for key in r.hidden.keys() {
            result.push_str(&format!("L{key}={} ", r.visible(key) as u8));
        }
        let mut printers = String::new();
        for (prefix, row) in
            [("P", rules::printer(&c, 0, bambu, expert, wrapping)), ("T", rules::filament(&c, 0, bambu))]
        {
            for k in row.disabled.keys() {
                printers.push_str(&format!("{prefix}F{k}={} ", row.enabled(k) as u8));
            }
            for k in row.hidden.keys() {
                printers.push_str(&format!("{prefix}L{k}={} ", row.visible(k) as u8));
            }
        }
        let previous = DynamicConfig::default();
        let mut updated = c.clone();
        let mut answers = update::Answers::default();
        answers.history = vec![yes; 32];
        update::process(
            &mut updated,
            &update::Context { global, bambu, previous: &previous, filaments: 2, variable: false, wrapping },
            &mut answers,
        )
        .unwrap();
        for key in c.diff(&updated) {
            printers.push_str(&format!("U{key}={} ", rules::number(&updated, &key, 0)));
        }
        let mut printer = c.clone();
        update::firmware(&mut printer, 0, &mut answers).unwrap();
        for (tag, mut next, tab) in [
            ("X", printer, rules::printer(&c, 0, bambu, expert, wrapping)),
            ("Y", c.clone(), rules::filament(&c, 0, bambu)),
        ] {
            for (k, v) in tab.corrections {
                next.insert(k, v);
            }
            for k in c.diff(&next) {
                printers.push_str(&format!("{tag}{k}={} ", rules::number(&next, &k, 0)));
            }
        }
        r.corrections.sort_by_key(|x| x.0);
        for (k, v) in r.corrections {
            c.insert(k, v);
            result.push_str(&format!("V{k}={} ", rules::number(&c, k, 0)));
        }
        println!("{result}{printers}");
    }
}
