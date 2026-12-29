#[path = "../examples/support/physical.rs"]
mod physical;

#[test]
fn physical_files_and_selection() -> orca_presets::Result<()> {
    let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let mut out = Vec::new();
    physical::replay(&home, include_bytes!("../../../oracle/presets/cases/physical.in").as_slice(), &mut out)?;
    std::fs::remove_dir(home.join("physical_printer"))?;
    std::fs::remove_dir(home)?;
    assert_eq!(String::from_utf8(out)?, include_str!("../../../oracle/presets/cases/physical.out"));
    Ok(())
}

#[test]
fn unlink_preserves_host_and_remaining_preset() -> orca_presets::Result<()> {
    let home = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let input = include_str!("../../../oracle/presets/cases/physical.in");
    let mut out = Vec::new();
    physical::replay(
        &home,
        format!("{}\n[\"unlink\",\"Printer Z\"]\n", input.lines().next().unwrap()).as_bytes(),
        &mut out,
    )?;
    let mut reload = Vec::new();
    physical::replay(&home, b"[\"select\",\"Lab\"]\n".as_slice(), &mut reload)?;
    let state: serde_json::Value = serde_json::from_slice(&reload)?;
    assert_eq!(state[0], "Lab * Printer A");
    assert_eq!(state[1]["Lab"][1]["print_host"], "lab.invalid");
    physical::replay(&home, b"[\"unlink\",\"Printer A\"]\n".as_slice(), std::io::sink())?;
    std::fs::remove_dir(home.join("physical_printer"))?;
    std::fs::remove_dir(home)?;
    Ok(())
}
