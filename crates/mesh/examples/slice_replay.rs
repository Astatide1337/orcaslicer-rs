use orca_mesh::{
    IndexedTriangleSet,
    slicer::{MeshSlicingParams, SlicingMode, slice_mesh},
};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let mut int = || t.next().unwrap().parse::<usize>().unwrap();
    let (n, m, k, choice) = (int(), int(), int(), int());
    let mode = [
        SlicingMode::Regular,
        SlicingMode::EvenOdd,
        SlicingMode::Positive,
        SlicingMode::PositiveLargestContour,
    ][choice % 4];
    let mut trafo = orca_geometry::Transformation::default();
    if choice >= 4 {
        trafo.matrix[0] = [0.7, -0.2, 0.3, 0.4];
        trafo.matrix[1] = [0.13, 1.1, -0.7, 0.8];
    }
    let v = (0..n)
        .map(|_| std::array::from_fn(|_| t.next().unwrap().parse().unwrap()))
        .collect();
    let f = (0..m)
        .map(|_| std::array::from_fn(|_| t.next().unwrap().parse().unwrap()))
        .collect();
    let zs: Vec<_> = t.map(|s| s.parse().unwrap()).collect();
    assert_eq!(zs.len(), k);
    let mesh = IndexedTriangleSet::new(v, f).unwrap();
    let mut line = String::new();
    for layer in slice_mesh(
        &mesh,
        &zs,
        MeshSlicingParams {
            mode,
            trafo,
            slicing_mode_normal_below_layer: if choice >= 4 { 3 } else { 0 },
            ..Default::default()
        },
    ) {
        write!(line, "{} ", layer.len()).unwrap();
        for p in layer {
            write!(line, "{} ", p.points.len()).unwrap();
            for q in p.points {
                write!(line, "{} {} ", q.x, q.y).unwrap()
            }
        }
    }
    line.push_str("end");
    line
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?))
    }
    Ok(())
}
#[test]
fn reference_layers() {
    let actual = include_str!("../../../oracle/mesh/slices.txt")
        .lines()
        .map(replay)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        actual,
        include_str!("../../../oracle/mesh/polygons.txt").trim()
    );
}
