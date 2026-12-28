//! JSON-lines replay for oracle/placeholder/placeholder.cpp.
use orca_config::{
    DynamicConfig, SubstitutionContext, SubstitutionRule, Value as V,
    placeholder::{Context, PlaceholderParser},
    static_config::{FullPrintConfig, StaticConfig},
};
use serde_json::{Value, json};
use std::io;

pub fn replay(r: &Value, ctx: &mut Context) -> Value {
    if r["continue"] != true {
        *ctx = Context::default()
    }
    let mut p = PlaceholderParser::default();
    for k in FullPrintConfig::keys() {
        p.config.get_or_create(k);
    }
    if !r["profile"].is_null() {
        let mut profile = DynamicConfig::default();
        let _ = profile.load_json(
            &serde_json::to_vec(&r["profile"]).unwrap(),
            &mut SubstitutionContext::new(SubstitutionRule::Enable),
            true,
        );
        p.apply_config(&profile);
    }
    if let Some(settings) = r["settings"].as_object() {
        for (k, v) in settings {
            p.config
                .set_deserialize(k, v.as_str().unwrap(), &mut SubstitutionContext::new(SubstitutionRule::Disable))
                .unwrap()
        }
    }
    if let Some(map) = r["map"].as_array() {
        p.external.insert("filament_map", V::Ints(map.iter().map(|n| n.as_i64().unwrap() as i32).collect()))
    }
    let mut outputs = DynamicConfig::default();
    if let Some(vars) = r["vars"].as_object() {
        for (k, v) in vars {
            let target = if k == "position" { &mut outputs } else { &mut p.config };
            target.insert(
                k,
                match v {
                    Value::Bool(b) => V::Bool(*b),
                    Value::String(s) => V::String(s.clone()),
                    Value::Array(a) if k == "is_extruder_used" => {
                        V::Bools(a.iter().map(|n| n.as_u64().unwrap() as u8).collect())
                    }
                    Value::Array(a) => V::Floats(a.iter().map(|n| n.as_f64().unwrap()).collect()),
                    _ if v.is_i64() => V::Int(v.as_i64().unwrap() as i32),
                    _ => V::Float(v.as_f64().unwrap()),
                },
            )
        }
    }
    if let Some(tags) = r["tags"].as_object() {
        for (k, v) in tags {
            p.set_deferred(k, v.as_str().unwrap())
        }
    }
    p.check_inactive_branches = r["check"] == true;
    let s = r["text"].as_str().unwrap();
    let out = if r["bool"] == true {
        PlaceholderParser::evaluate_boolean_expression(s, &p.config, None).map(|b| b.to_string())
    } else {
        p.process(
            s,
            r["id"].as_u64().unwrap_or(0) as usize,
            None,
            Some(&mut outputs),
            (r["context"] != false).then_some(ctx),
        )
    };
    match out {
        Ok(s) => json!({"ok":s}),
        Err(e) => json!({"error":e}),
    }
}
#[allow(dead_code, reason = "tests include this file for replay")]
fn main() {
    let mut ctx = Context::default();
    for line in io::stdin().lines() {
        println!("{}", replay(&serde_json::from_str(&line.unwrap()).unwrap(), &mut ctx))
    }
}
