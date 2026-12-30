//! Compare independent inlets and shared heads with the pinned MultiNozzleUtils.cpp.
use orca_toolorder::grouping::ChangeTimes;
use serde_json::json;
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn reference_transport() {
    let Some(oracle) = std::env::var_os("ORCA_AMS_POSITION_ORACLE") else { return };
    let mut state = 827u32;
    let mut random = |n: usize| {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 16) as usize % n
    };
    let mut inputs = vec![];
    let mut actual = vec![];
    for _ in 0..512 {
        let used: Vec<_> = (0..random(8) + 1).collect();
        let groups: Vec<_> = used.iter().map(|_| random(4)).collect();
        let mounts: Vec<_> = (0..random(5) + 1).map(|_| random(2)).collect();
        let filaments: Vec<_> = (0..24).map(|_| random(used.len())).collect();
        let heads: Vec<_> = filaments.iter().map(|_| random(mounts.len())).collect();
        let times = ChangeTimes {
            standard_load: (random(1024) + 1) as f32 / 8.,
            standard_unload: (random(1024) + 1) as f32 / 8.,
            preload: (0..4).map(|_| random(2) == 1).collect(),
            ..Default::default()
        };
        let times = ChangeTimes {
            selector_load: times.standard_load / 2.,
            selector_unload: times.standard_unload / 2.,
            ..times
        };
        actual.push(times.transport(
            filaments.iter().copied().zip(heads.iter().copied()),
            &groups.iter().copied().enumerate().collect(),
            &mounts.iter().copied().enumerate().collect(),
        ));
        inputs.push(json!({"used":used,"assignment":[],"groups":groups,"mounts":mounts,"filaments":filaments,
            "heads":heads,"load":times.standard_load,"unload":times.standard_unload,"preload":times.preload}));
    }
    let mut child = Command::new(oracle).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(&serde_json::to_vec(&inputs).unwrap()).unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    let expected: Vec<(f64, f64)> = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(expected.len(), actual.len());
    for (i, (rust, cpp)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(*rust, cpp, "case {i}: {}", inputs[i]);
    }
    println!("512/512 actual and sliced change times matched, seed 827");
}
