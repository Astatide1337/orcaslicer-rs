//! Repeats the requests of main.cpp: `flush_replay <answers.txt>`.
use orca_config::flush::FlushVolumes;
use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule, defs::PRINT_CONFIG};
use std::path::Path;

fn check(answers: &str) -> usize {
    let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resources");
    let sets: Vec<_> = (0..4).map(|n| FlushVolumes::new(&resources, n)).collect();
    let mut wrong = 0;
    for line in answers.lines() {
        let (kind, rest) = line.split_once(' ').unwrap();
        let (ours, theirs) = if kind == "min" {
            let (settings, theirs) = rest.split_once(' ').unwrap();
            let mut config = DynamicConfig::new(&PRINT_CONFIG);
            let mut context = SubstitutionContext::new(SubstitutionRule::Disable);
            for (key, value) in settings.split(';').map(|s| s.split_once('=').unwrap()) {
                config.set_deserialize(key, value, &mut context).unwrap();
            }
            let numbers = theirs.split(' ').map(|v| v.parse().unwrap()).collect::<Vec<i32>>();
            (config.min_flush_volumes(0), numbers)
        } else {
            let n: Vec<i32> = rest.split(' ').map(|v| v.parse().unwrap()).collect();
            let color = |at: usize| std::array::from_fn(|i| n[at + i] as u8);
            (vec![sets[n[0] as usize].volume(color(2), color(6), n[1])], vec![n[10]])
        };
        if ours != theirs {
            wrong += 1;
            eprintln!("{line}: {ours:?}");
        }
    }
    wrong
}

fn main() {
    let answers = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let wrong = check(&answers);
    println!("{} requests, {wrong} differ", answers.lines().count());
    std::process::exit(i32::from(wrong > 0));
}

#[test]
fn stored_volumes_are_identical() {
    assert_eq!(check(include_str!("answers.txt")), 0);
}
