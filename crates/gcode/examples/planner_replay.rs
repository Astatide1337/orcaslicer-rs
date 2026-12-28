use orca_gcode::processor::*;
use std::fmt::Write;
fn totals(s: &mut String, m: &TimeMachine) {
    for bits in [
        m.time.to_bits(),
        m.prepare_time.to_bits() as u64,
        m.first_layer_time.to_bits() as u64,
        m.custom_time.to_bits() as u64,
    ] {
        write!(s, "{bits:x} ").unwrap();
    }
}
fn replay(input: &str) -> String {
    let mut words = input.split_whitespace();
    let mut out = String::new();
    while let Some(k) = words.next() {
        let mut number = || words.next().unwrap().parse::<f32>().unwrap();
        let n = number() as usize;
        let keep = number() as usize;
        let mut m = TimeMachine::default();
        m.enabled = true;
        m.klipper = k == "1";
        let mut r = ProcessorResult::default();
        r.moves.push(MoveVertex::default());
        for i in 1..=n {
            let kind = if i % 3 != 0 { MoveType::Extrude } else { MoveType::Travel };
            let mut b = TimeBlock {
                distance: number(),
                acceleration: number(),
                max_entry: number(),
                safe: number(),
                max_mcr_entry_sqr: number(),
                mcr_delta: number(),
                entry: number(),
                cruise: number(),
                nominal: number() != 0.,
                recalculate: true,
                layer_id: (i % 3) as u32,
                prepare: i % 2 != 0,
                move_id: i,
                line_id: i as u32,
                kind,
                ..Default::default()
            };
            b.calculate_trapezoid();
            m.blocks.push(b);
            let f = i as f32;
            r.moves.push(MoveVertex {
                kind,
                position: [f * 1.7, f * 0.4, f * 0.05],
                width: f * 0.35,
                ..Default::default()
            });
        }
        m.calculate_time(&mut r, 0, keep, 1.7, MoveType::Travel, false);
        totals(&mut out, &m);
        write!(out, "{:x} ", m.blocks.len()).unwrap();
        for b in &m.blocks {
            for x in [b.entry, b.exit, b.max_entry] {
                write!(out, "{:x} ", x.to_bits()).unwrap();
            }
        }
        m.calculate_time(&mut r, 0, 0, 0., MoveType::Noop, true);
        totals(&mut out, &m);
        for v in r.moves {
            write!(out, "{:x} {:x} ", v.time[0].to_bits(), v.actual_feedrate.to_bits()).unwrap();
        }
        for v in m.speed_moves {
            write!(out, "{:x} {:x} ", v.move_id, v.feedrate.to_bits()).unwrap();
            if let Some(m) = v.interpolated {
                for x in m.position.into_iter().chain([m.width]) {
                    write!(out, "{:x} ", x.to_bits()).unwrap();
                }
            }
        }
        out.push('\n');
    }
    out
}
fn main() {
    print!("{}", replay(&std::io::read_to_string(std::io::stdin()).unwrap()));
}
#[test]
fn planner() {
    assert_eq!(
        replay(include_str!("../../../oracle/gcode/planner.txt")),
        include_str!("../../../oracle/gcode/planner.out")
    );
}
