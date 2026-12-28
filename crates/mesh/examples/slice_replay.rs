use orca_mesh::{
    IndexedTriangleSet,
    slicer::{MeshSlicingParams, SlicingMode, slice_mesh},
};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn replay(row: &str, action: &str) -> String {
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
    if action == "cut" {
        for z in zs {
            let (upper, lower) = orca_mesh::slicer::cut_mesh(&mesh, z, Default::default());
            for part in [upper, lower] {
                write!(line, "{} {} ", part.vertices().len(), part.indices().len()).unwrap();
                for x in part.vertices().iter().flatten() {
                    write!(line, "{:x} ", x.to_bits()).unwrap()
                }
                for x in part.indices().iter().flatten() {
                    write!(line, "{x} ").unwrap()
                }
            }
        }
        line.push_str("end");
        return line;
    }
    let layers = if action == "slabs" {
        let s = orca_mesh::slicer::slice_mesh_slabs(
            &mesh,
            &zs,
            MeshSlicingParams {
                trafo,
                ..Default::default()
            },
        );
        for (p, n) in s.vertical_points {
            for x in p.into_iter().chain(n) {
                write!(line, "{:x} ", x.to_bits()).unwrap()
            }
        }
        s.top.into_iter().chain(s.bottom).collect()
    } else {
        slice_mesh(
            &mesh,
            &zs,
            MeshSlicingParams {
                mode,
                trafo,
                slicing_mode_normal_below_layer: if choice >= 4 { 3 } else { 0 },
                ..Default::default()
            },
        )
    };
    for layer in layers {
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
        println!(
            "{}",
            replay(&row?, &std::env::args().nth(1).unwrap_or_default())
        )
    }
    Ok(())
}
#[test]
fn reference_layers() {
    let actual = include_str!("../../../oracle/mesh/slices.txt")
        .lines()
        .map(|r| replay(r, ""))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        actual,
        include_str!("../../../oracle/mesh/polygons.txt").trim()
    );
}
#[test]
fn reference_slabs() {
    let actual = include_str!("../../../oracle/mesh/slices.txt")
        .lines()
        .map(|r| replay(r, "slabs"))
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        actual,
        include_str!("../../../oracle/mesh/slabs.txt").trim()
    );
}
#[test]
fn reference_cut() {
    let row = include_str!("../../../oracle/mesh/slices.txt")
        .lines()
        .next()
        .unwrap();
    assert_eq!(
        replay(row, "cut"),
        include_str!("../../../oracle/mesh/cut.txt").trim()
    );
}
