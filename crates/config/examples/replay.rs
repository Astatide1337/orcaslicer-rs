//! Answers the requests described in `oracle/config/replay.cpp`.

use orca_config::defs::{CLI_ACTIONS, CLI_MISC, CLI_TRANSFORM, PRINT_AND_CLI, PRINT_CONFIG};
use orca_config::{ConfigError, DynamicConfig, SubstitutionContext, SubstitutionRule};
use serde_json::Value;
use std::fmt::Write;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn quoted(s: &str) -> String {
    serde_json::to_string(s).expect("text is always valid JSON")
}

fn print(out: &mut String, config: &DynamicConfig, context: &SubstitutionContext) -> Result<()> {
    for s in &context.substitutions {
        writeln!(out, "substituted {} {} {}", s.def.key, s.new_value.serialize()?, quoted(&s.old_value))?;
    }
    for (key, option) in config.iter() {
        match option.serialize() {
            Ok(text) => writeln!(out, "{key} {}", quoted(&text))?,
            Err(_) => writeln!(out, "{key} unprintable")?,
        }
    }
    Ok(())
}

pub fn replay(request: &str) -> Result<String> {
    let r: Value = serde_json::from_str(request)?;
    let text = |name: &str| r[name].as_str().unwrap_or_default();
    let flag = |name: &str| r[name].as_bool().unwrap_or(false);
    let mut config = DynamicConfig::default();
    let mut context = SubstitutionContext::new(SubstitutionRule::Enable);
    let mut out = format!("request {request}\n");
    if !r["json"].is_null() || !r["json_file"].is_null() {
        let data =
            if r["json"].is_null() { std::fs::read(text("json_file"))? } else { serde_json::to_vec(&r["json"])? };
        let loaded = config.load_json(&data, &mut context, !flag("project"));
        out += if loaded.is_ok() { "ok\n" } else { "failed\n" };
        for (key, value) in loaded.unwrap_or_default() {
            writeln!(out, "header {key} {}", quoted(&value))?;
        }
        for key in &context.unrecognized_keys {
            writeln!(out, "ignored {}", quoted(key))?;
        }
        print(&mut out, &config, &context)?;
        if flag("save") {
            match config.to_json("a \"name\"", "User", "2.5.5.0") {
                Ok(saved) => writeln!(out, "saved {}", quoted(&saved))?,
                Err(_) => out += "unprintable\n",
            }
        }
    } else if let Some(args) = r["cli"].as_array() {
        let args: Vec<String> = args.iter().filter_map(|a| a.as_str().map(str::to_string)).collect();
        let mut config = DynamicConfig::new(&PRINT_AND_CLI);
        match config.read_cli(&args) {
            Err(message) => writeln!(out, "failed {}", quoted(&(message + "\n")))?,
            Ok(found) => {
                out += "ok\n";
                for arg in &found.extra {
                    writeln!(out, "extra {}", quoted(arg))?;
                }
                for key in &found.keys {
                    writeln!(out, "key {}", quoted(key))?;
                }
                print(&mut out, &config, &context)?;
            }
        }
    } else if let Some(show_defaults) = r["help"].as_bool() {
        for def in [&CLI_ACTIONS, &CLI_TRANSFORM, &CLI_MISC, &PRINT_CONFIG] {
            writeln!(out, "help {}", quoted(&def.cli_help(show_defaults, |_| true)?))?;
        }
    } else {
        let gcode = !r["gcode"].is_null() || !r["gcode_file"].is_null();
        let loaded: std::result::Result<(), ConfigError> = if !r["ini"].is_null() {
            config.load_ini(text("ini"), &mut context)
        } else if !r["commented"].is_null() {
            config.load_commented_ini(text("commented"), &mut context)
        } else if r["gcode"].is_null() {
            config.load_gcode(&std::fs::read(text("gcode_file"))?, &mut context)
        } else {
            config.load_gcode(text("gcode").as_bytes(), &mut context)
        };
        match loaded {
            Ok(()) => {
                out += "ok\n";
                print(&mut out, &config, &context)?;
            }
            Err(e) => {
                writeln!(out, "failed{}", if gcode { String::new() } else { format!(" {}", quoted(&e.to_string())) })?;
                // The reference loses its record of substitutions here.
                print(&mut out, &config, &SubstitutionContext::new(SubstitutionRule::Enable))?;
            }
        }
    }
    Ok(out)
}

#[allow(dead_code, reason = "tests include this file for `replay`")]
fn main() -> Result<()> {
    use std::io::{BufRead, Write};
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for request in std::io::stdin().lock().lines() {
        out.write_all(replay(&request?)?.as_bytes())?;
    }
    Ok(())
}
