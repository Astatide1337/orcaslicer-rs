use orca_config::{SubstitutionContext, SubstitutionRule};
use orca_presets::{Kind, PresetBundle, Result};
use std::{collections::BTreeMap, io::Write, path::Path};
fn main() -> Result<()> {
    let a: Vec<_> = std::env::args().collect();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[2])?);
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Enable);
    let b = PresetBundle::load_vendors(Path::new(&a[3]), &a[4..], &mut ctx)?;
    for k in Kind::ALL {
        for p in b.collection(k).ordered() {
            let c: BTreeMap<_, _> = p.config.iter().map(|(k, v)| (k, v.serialize().unwrap())).collect();
            serde_json::to_writer(
                &mut out,
                &(k.name(), &p.name, &p.alias, &p.renamed_from, &p.filament_id, &p.setting_id, c),
            )?;
            writeln!(out)?;
        }
    }
    Ok(())
}
