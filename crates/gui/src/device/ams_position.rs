//! SelectMachine.cpp proposal and uiAMSBestPositionPopup.cpp presentation.
use super::*;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Read,
};

#[derive(Deserialize)]
pub(super) struct Sequence {
    optimal_assignment: Vec<i32>,
    #[serde(alias = "sequence")]
    filament_sequence: Vec<usize>,
    nozzle_sequence: Vec<i32>,
    #[serde(skip)]
    heads: BTreeMap<usize, usize>,
}

impl Sequence {
    pub(super) fn read(path: &Path, plate: usize, nozzles: &[orca_project::UsedNozzle]) -> Option<Self> {
        let mut archive = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
        let file = archive.by_name("Metadata/filament_sequence.json").ok()?;
        let mut plates: BTreeMap<String, Self> = serde_json::from_reader(file.take(16 * 1024 * 1024)).ok()?;
        let mut sequence = plates.remove(&format!("plate_{plate}"))?;
        sequence.heads = nozzles.iter().map(|n| (n.id, n.extruder)).collect();
        Some(sequence)
    }

    pub(super) fn changes(&self) -> impl Iterator<Item = usize> + '_ {
        self.filament_sequence.iter().filter_map(|id| id.checked_sub(1))
    }

    pub(super) fn used(&self) -> BTreeSet<usize> {
        self.filament_sequence.iter().filter_map(|f| f.checked_sub(1)).collect()
    }

    pub(super) fn advice(&self, installed: bool, current: &BTreeMap<usize, u8>, times: [f64; 2]) -> Option<Advice> {
        let used = self.used();
        if !installed || used.is_empty() || used.iter().any(|f| !current.contains_key(f)) {
            return None;
        }
        let target = suggested_positions(&self.optimal_assignment, &used, current);
        let moves: BTreeMap<_, _> = target.into_iter().filter(|(f, pos)| current.get(f) != Some(pos)).collect();
        let seconds = time_gap(
            self.filament_sequence
                .iter()
                .zip(&self.nozzle_sequence)
                .filter_map(|(&f, &head)| Some((f.checked_sub(1)?, head))),
            current,
            &self.heads,
            times,
        );
        Some(Advice { moves, seconds })
    }
}

pub(super) struct Advice {
    pub moves: BTreeMap<usize, u8>,
    pub seconds: f32,
}

pub(super) fn format_time(seconds: f32) -> String {
    let seconds = seconds.abs().round() as u32;
    if seconds >= 60 { format!("{}m{}s", seconds / 60, seconds % 60) } else { format!("{seconds}s") }
}

fn suggested_positions(
    assignment: &[i32],
    used: &BTreeSet<usize>,
    current: &BTreeMap<usize, u8>,
) -> BTreeMap<usize, u8> {
    let mut groups: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
    for &f in used {
        if let Some(&group) = assignment.get(f) {
            groups.entry(group).or_default().push(f);
        }
    }
    let groups: Vec<_> = groups.into_values().collect();
    match groups.as_slice() {
        [_] => {
            let a = current.values().filter(|&&pos| pos == 0).count();
            current.keys().map(|&f| (f, u8::from(a < current.len() - a))).collect()
        }
        [first, second] => {
            let cost = |a| {
                first.iter().filter(|f| current.get(f) != Some(&a)).count()
                    + second.iter().filter(|f| current.get(f) != Some(&(1 - a))).count()
            };
            let a = u8::from(cost(0) > cost(1));
            first.iter().map(|&f| (f, a)).chain(second.iter().map(|&f| (f, 1 - a))).collect()
        }
        _ => BTreeMap::new(),
    }
}

// MultiNozzleUtils::simulate_filament_change_time with AMS preload disabled as in SelectMachine.cpp.
fn time_gap(
    changes: impl IntoIterator<Item = (usize, i32)>,
    inlet: &BTreeMap<usize, u8>,
    heads: &BTreeMap<usize, usize>,
    [load, unload]: [f64; 2],
) -> f32 {
    let times = orca_toolorder::grouping::ChangeTimes {
        standard_load: load as f32,
        standard_unload: unload as f32,
        selector_load: load as f32 * 0.5,
        selector_unload: unload as f32 * 0.5,
        preload: vec![],
    };
    let groups = inlet.iter().map(|(&f, &g)| (f, usize::from(g))).collect();
    let changes = changes.into_iter().filter_map(|(f, n)| Some((f, usize::try_from(n).ok()?)));
    let (actual, sliced) = times.transport(changes, &groups, heads);
    (actual - sliced) as f32
}

#[cfg(test)]
#[test]
fn selector_positions_and_savings() {
    let current = BTreeMap::from([(0, 0), (1, 0), (2, 1), (3, 0)]);
    let used = BTreeSet::from([0, 1, 2]);
    assert_eq!(suggested_positions(&[9, 3, 9], &used, &current), BTreeMap::from([(0, 1), (1, 0), (2, 1)]));
    assert_eq!(suggested_positions(&[1, 1, 1], &used, &current), BTreeMap::from([(0, 0), (1, 0), (2, 0), (3, 0)]));
    assert_eq!(suggested_positions(&[1, 2], &BTreeSet::from([0, 1]), &current), BTreeMap::from([(0, 0), (1, 1)]));
    let seq = [(0, 0), (1, 1), (0, 0), (1, 1)];
    assert_eq!(time_gap(seq, &current, &[(0, 0), (1, 1)].into(), [4., 8.]), 32.);
    assert_eq!(time_gap(seq, &BTreeMap::from([(0, 0), (1, 1)]), &[(0, 0), (1, 1)].into(), [4., 8.]), 0.);
}

#[cfg(test)]
#[test]
fn reference_inlet_advice() {
    use serde_json::{Value, json};
    use std::{
        io::Write,
        process::{Command, Stdio},
    };

    let Some(oracle) = std::env::var_os("ORCA_AMS_POSITION_ORACLE") else { return };
    let mut state = 771u32;
    let mut random = |n| {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 16) % n
    };
    let mut inputs = Vec::new();
    let mut expected = Vec::new();
    for _ in 0..256 {
        let count = (random(7) + 1) as usize;
        let used: BTreeSet<_> = (0..count).collect();
        let group_count = random(3) + 1;
        let assignment: Vec<i32> = (0..count).map(|_| random(group_count) as i32).collect();
        let groups: Vec<u8> = (0..count).map(|_| random(2) as u8).collect();
        let current: BTreeMap<_, _> = groups.iter().copied().enumerate().collect();
        let filaments: Vec<usize> = (0..30).map(|_| random(count as u32) as usize).collect();
        let heads: Vec<i32> = filaments.iter().map(|&f| assignment[f] % 2).collect();
        let load = f64::from(random(950) + 1) / 13.;
        let unload = f64::from(random(950) + 1) / 9.;
        let target: Vec<_> = suggested_positions(&assignment, &used, &current).into_iter().collect();
        let gap = time_gap(
            filaments.iter().copied().zip(heads.iter().copied()),
            &current,
            &[(0, 0), (1, 1)].into(),
            [load, unload],
        );
        expected.push((target, gap));
        inputs.push(json!({"used":used, "assignment":assignment, "groups":groups, "filaments":filaments,
            "heads":heads, "load":load, "unload":unload}));
    }
    let mut child = Command::new(oracle).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(&serde_json::to_vec(&inputs).unwrap()).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let actual: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(actual.len(), expected.len());
    for (i, (cpp, (target, gap))) in actual.iter().zip(expected).enumerate() {
        assert_eq!(cpp["target"], json!(target), "case {i}");
        assert_eq!(cpp["gap"].as_f64().unwrap() as f32, gap, "case {i}");
    }
    println!("256/256 C++ AMS arrangement and time simulations matched, seed 771");
}

#[test]
fn shared_head_does_not_offer_false_savings() {
    let mut sequence = Sequence {
        optimal_assignment: vec![0, 0, 0, 1],
        filament_sequence: vec![2, 4, 2],
        nozzle_sequence: vec![0, 1, 0],
        heads: [(0, 0), (1, 0)].into(),
    };
    let current = BTreeMap::from([(1, 0), (3, 0)]);
    let advice = sequence.advice(true, &current, [4., 2.]).unwrap();
    assert_eq!(advice.moves, [(3, 1)].into());
    assert_eq!(advice.seconds, 0.);
    sequence.heads.insert(1, 1);
    assert_eq!(sequence.advice(true, &current, [4., 2.]).unwrap().seconds, 8.);
    assert!(sequence.advice(false, &current, [4., 2.]).is_none());
}
