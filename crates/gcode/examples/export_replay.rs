use orca_config::{enums::GCodeFlavor, static_config::PrintConfig};
use orca_gcode::processor::{ExportValues, GCodeProcessor};
use std::fmt::Write;
fn replay(input: &str, flags: u32) -> String {
    let mut config = PrintConfig {
        gcode_flavor: if flags & 2 != 0 { GCodeFlavor::Klipper } else { GCodeFlavor::MarlinFirmware },
        disable_m73: flags & 4 != 0,
        filament_diameter: vec![1.75, 1.75],
        filament_density: vec![1.245, 1.32],
        filament_cost: vec![26.1, 24.7],
        filament_map: vec![1, 1],
        ..Default::default()
    };
    if flags & 8 != 0 {
        config.enable_pre_heating = true;
        config.nozzle_temperature = vec![220, 240];
        config.nozzle_temperature_initial_layer = vec![225, 245];
        config.filament_pre_cooling_temperature = vec![180, 190];
        config.filament_preheat_temperature_delta = vec![5., 10.];
        config.hotend_heating_rate = vec![3., 5.];
        config.hotend_cooling_rate = vec![2., 3.];
        config.physical_extruder_map = vec![1, 0];
        config.extruder_max_nozzle_count = vec![1, 2];
    }
    if flags & 16 != 0 {
        config.ooze_prevention = true;
        config.single_extruder_multi_material = false;
        config.preheat_time = 45.;
        config.preheat_steps = 3;
    }
    let mut processor = GCodeProcessor::with_printer(config, flags & 1 != 0);
    processor.process_buffer(input);
    if flags & 8 != 0 {
        processor.result.nozzle_group = Some(orca_gcode::processor::NozzleGroup {
            first: vec![0, 1],
            extruders: [(0, 0), (1, 1)].into(),
            ..Default::default()
        });
    }
    let (result, mut out) = processor.finalize_export(input, &ExportValues::default());
    out.push_str("\nENDS\n");
    for x in result.lines_ends {
        write!(out, "{x} ").unwrap();
    }
    out.push_str("\nIDS\n");
    for v in result.moves {
        write!(out, "{} ", v.gcode_id).unwrap();
    }
    out.push('\n');
    out
}
fn main() {
    print!(
        "{}",
        replay(&std::io::read_to_string(std::io::stdin()).unwrap(), std::env::args().nth(1).unwrap().parse().unwrap())
    );
}
#[test]
fn export() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/export.txt"), 0),
        include_str!("../../../oracle/gcode/export.out")
    );
}
#[test]
fn heaters() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/heaters.txt"), 8),
        include_str!("../../../oracle/gcode/heaters.out")
    );
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/preheat.txt"), 16),
        include_str!("../../../oracle/gcode/preheat.out")
    );
}
