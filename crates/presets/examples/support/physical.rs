use orca_config::{SubstitutionContext, SubstitutionRule, Value};
use orca_presets::{PhysicalPrinter, PhysicalPrinters, Result};
use serde_json::{Value as Json, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, Write},
    path::Path,
};

pub fn replay(home: &Path, input: impl BufRead, mut out: impl Write) -> Result<()> {
    let dir = home.join("physical_printer");
    let mut printers = PhysicalPrinters::default();
    let errors = printers.load(&dir, &mut SubstitutionContext::new(SubstitutionRule::Enable))?;
    if !errors.is_empty() {
        return Err(errors.join("\n").into());
    }
    for line in input.lines() {
        let row: Json = serde_json::from_str(&line?)?;
        let name = row[1].as_str().ok_or("missing name")?;
        match row[0].as_str() {
            Some("save") => {
                let mut printer =
                    PhysicalPrinter { preset_names: serde_json::from_value(row[2].clone())?, ..Default::default() };
                printer.config.insert("print_host", Value::String(row[3].as_str().unwrap().into()));
                printers.save(&dir, name, printer, row[4].as_str())?;
            }
            Some("select") => printers.select(name),
            Some("delete") => {
                printers.select(name);
                printers.delete(&dir, name)?;
            }
            Some("unlink") => printers.remove_preset(&dir, name)?,
            _ => return Err("unknown printer operation".into()),
        }
        let mut state = BTreeMap::new();
        for (name, p) in printers.printers() {
            let config: BTreeMap<_, _> = p.config.iter().map(|(k, v)| (k, v.serialize().unwrap())).collect();
            state.insert(name, json!([p.preset_names, config, fs::read_to_string(dir.join(format!("{name}.json")))?]));
        }
        writeln!(out, "{}", json!([printers.selected_full_name(), state]))?;
    }
    Ok(())
}
