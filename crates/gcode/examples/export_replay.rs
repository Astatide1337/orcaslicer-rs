use orca_config::{enums::GCodeFlavor, static_config::PrintConfig};
use orca_gcode::processor::{ExportValues, GCodeProcessor};
use std::fmt::Write;
fn replay(input: &str, flags: u32) -> String {
    let config = PrintConfig {
        gcode_flavor: if flags & 2 != 0 { GCodeFlavor::Klipper } else { GCodeFlavor::MarlinFirmware },
        disable_m73: flags & 4 != 0,
        filament_diameter: vec![1.75, 1.75],
        filament_density: vec![1.245, 1.32],
        filament_cost: vec![26.1, 24.7],
        filament_map: vec![1, 1],
        ..Default::default()
    };
    let mut processor = GCodeProcessor::with_printer(config, flags & 1 != 0);
    processor.process_buffer(input);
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
