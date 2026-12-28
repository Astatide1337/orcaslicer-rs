use orca_config::{SubstitutionContext, SubstitutionRule};
use orca_presets::{Kind, PresetBundle, Result};
use std::{collections::BTreeMap, io::Write, path::Path};
fn main() -> Result<()> {
    let a: Vec<_> = std::env::args().collect();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[2])?);
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
    if a.len() == 4 {
        let mut c = orca_config::DynamicConfig::default();
        write!(out, "{}", if c.load_json_file(Path::new(&a[3]), &mut ctx, true).is_ok() { "ok" } else { "error" })?;
        return Ok(());
    }
    let mut b = PresetBundle::load_vendors(Path::new(&a[3]), &a[4..], &mut ctx)?;
    for k in Kind::ALL {
        for p in b.collection(k).ordered() {
            let c: BTreeMap<_, _> = p.config.iter().map(|(k, v)| (k, exact(v))).collect();
            serde_json::to_writer(
                &mut out,
                &(k.name(), &p.name, &p.alias, &p.renamed_from, &p.filament_id, &p.setting_id, c),
            )?;
            writeln!(out)?;
        }
    }
    let home = Path::new(&a[1]);
    for line in std::io::stdin().lines() {
        let req: serde_json::Value = serde_json::from_str(&line?)?;
        let s = |i: usize| req[i].as_str().unwrap();
        b.printers.select(s(0), true)?;
        b.filaments.select(s(1), true)?;
        b.prints.select(s(2), true)?;
        b.filament_names = vec![s(1).into()];
        b.prints
            .edited
            .as_mut()
            .unwrap()
            .config
            .insert("wall_loops", orca_config::Value::Int(req[3].as_i64().unwrap() as i32));
        let p = b.printers.selected()?;
        let f = b.filaments.selected()?;
        let process = b.prints.selected()?;
        writeln!(
            out,
            "{}",
            serde_json::json!([
                b.prints.dirty_options(),
                process.compatible_with(p),
                f.compatible_with(p),
                f.compatible_with(process)
            ])
        )?;
        for c in [b.full_config(true)?, b.full_config_secure()?] {
            let values: BTreeMap<_, _> = c.iter().map(|(k, v)| (k, exact(v))).collect();
            serde_json::to_writer(&mut out, &values)?;
            writeln!(out)?;
        }
        if req.get(4).is_some() {
            let name = s(4);
            b.prints.save_as(&home.join("rust"), name, "2.5.5", false)?;
            if std::env::var_os("PREPARE").is_none() {
                let u = b.prints.parse_user(
                    Kind::Process,
                    &std::fs::read(home.join(format!("cpp/{name}.json")))?,
                    &mut ctx,
                )?;
                writeln!(out, "{}", serde_json::json!([u.name, u.inherits(), u.config.int("wall_loops")]))?;
            }
        }
    }
    Ok(())
}

fn exact(opt: &orca_config::ConfigOption) -> String {
    use orca_config::Value::*;
    use std::fmt::Write;
    let mut s = opt.serialize().unwrap();
    let mut add = |x: &f64| write!(s, "#{:016x}", x.to_bits()).unwrap();
    match &opt.value {
        Float(d) | Percent(d) => add(d),
        FloatOrPercent(d) => add(&d.value),
        Floats(ds) | Percents(ds) => ds.iter().for_each(add),
        FloatsOrPercents(ds) => ds.iter().for_each(|d| add(&d.value)),
        Point(p) => p.iter().for_each(add),
        Point3(p) => p.iter().for_each(add),
        Points(ps) => ps.iter().flatten().for_each(add),
        PointsGroups(gs) => gs.iter().flatten().flatten().for_each(add),
        _ => {}
    }
    s
}
