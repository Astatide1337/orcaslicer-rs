//! tests/fff_print/test_flow.cpp
use orca_config::FloatOrPercent;
use orca_toolpath::{Flow, FlowRole};
use std::f64::consts::FRAC_PI_4;

fn near(value: f32, expected: f64) {
    assert!((f64::from(value) - expected).abs() <= 1e-5 * expected.abs(), "{value} != {expected}");
}

fn flow(role: FlowRole, width: f64, nozzle: f32, height: f32) -> Flow {
    Flow::new_from_config_width(role, FloatOrPercent::new(width, false), nozzle, height).unwrap()
}

#[test]
fn flow_math_for_non_bridges() {
    let (nozzle, height) = (0.4f32, 0.4f32);
    let loss = f64::from(height) * (1. - FRAC_PI_4);
    for role in [FlowRole::ExternalPerimeter, FlowRole::Perimeter] {
        near(flow(role, 0., nozzle, height).spacing, 1.125 * f64::from(nozzle) - loss);
        near(flow(role, 1., nozzle, height).spacing, 1. - loss);
    }
    for height in [0.15, 0.25] {
        near(flow(FlowRole::Perimeter, 0., 0.25, height).width, 1.125 * 0.25);
    }
}

#[test]
fn flow_math_for_bridges() {
    let bridge = Flow::bridging_flow(0.4, 0.4);
    near(bridge.width, 0.4f32.into());
    near(bridge.spacing, f64::from(0.4f32) + 0.05);
}

#[test]
fn a_flow_ratio_scales_the_cross_section_of_a_line() {
    for (width, ratio) in [(0.2, 0.95), (0.2, 0.5), (0.3, 0.95), (0.2, 1.2)] {
        let flow = Flow::new(width, 0.2, 0.2).unwrap();
        let expected = ratio * flow.mm3_per_mm().unwrap();
        let scaled = flow.with_flow_ratio(ratio).unwrap().mm3_per_mm().unwrap();
        assert!((scaled - expected).abs() <= 1e-4 * expected, "{width} x {ratio}: {scaled} != {expected}");
    }
}
