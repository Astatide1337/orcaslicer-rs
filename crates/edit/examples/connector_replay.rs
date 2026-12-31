use orca_edit::{Connector, ConnectorKind::*, ConnectorShape::*, ConnectorStyle::*, apply_cut_connectors};
use orca_geometry::assemble_transform;
use orca_model::{CutId, ModelObject};
use std::fmt::Write;
fn replay(line: &str) -> String {
    let mut it = line.split_whitespace();
    let [t, s, shape, count, x, y, z, a] = std::array::from_fn(|_| it.next().unwrap().parse::<f64>().unwrap());
    let [radius, height, radius_tolerance, height_tolerance, z_angle, space, bulge] =
        std::array::from_fn(|_| it.next().unwrap().parse::<f32>().unwrap());
    let mut obj = ModelObject {
        cut_id: Some(CutId { id: 1, check_sum: 1, connectors_cnt: count as usize }),
        ..Default::default()
    };
    let connector = Connector {
        kind: [Plug, Dowel, Snap][t as usize],
        style: [Prism, Frustum][s as usize],
        shape: [Triangle, Square, Hexagon, Circle][shape as usize],
        position: [x, y, z],
        rotation: assemble_transform([0.; 3], [a, 0., 0.], [1.; 3], [1.; 3]),
        radius,
        height,
        radius_tolerance,
        height_tolerance,
        z_angle,
    };
    let start = apply_cut_connectors(&mut obj, &[connector], "joint", space, bulge, |_, _| true).unwrap();
    let v = &obj.volumes[start];
    let info = v.cut_info.as_ref().unwrap();
    let mut out = format!(
        "{} {} {} {} {:x} {:x} ",
        obj.cut_id.unwrap().connectors_cnt,
        v.name,
        v.kind as i32,
        info.connector_type,
        info.radius_tolerance.to_bits(),
        info.height_tolerance.to_bits()
    );
    for x in v.transform.matrix.iter().flatten() {
        write!(out, "{:x} ", x.to_bits()).unwrap()
    }
    write!(out, "{} {} ", v.mesh.vertices().len(), v.mesh.indices().len()).unwrap();
    for x in v.mesh.vertices().iter().flatten() {
        write!(out, "{:x} ", x.to_bits()).unwrap()
    }
    for f in v.mesh.indices().iter().flatten() {
        write!(out, "{f} ").unwrap()
    }
    out.push_str("end");
    out
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference_connectors() {
    let input = include_str!("../../../oracle/edit/connector.txt");
    let expected = include_str!("../../../oracle/edit/connector_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
