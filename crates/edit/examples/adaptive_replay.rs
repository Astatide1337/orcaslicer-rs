use orca_edit::texture::{Refinement, subdivide_adaptive};
use orca_mesh::IndexedTriangleSet;
use std::fmt::Write;
fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [x, y, z, target, border, minimum, chord_tolerance, color_edge] =
        std::array::from_fn(|_| fields.next().unwrap().parse::<f32>().unwrap());
    let max_triangles = fields.next().unwrap().parse().unwrap();
    let mask = fields.next().unwrap().parse::<u32>().unwrap();
    let mode = fields.next().unwrap().parse::<u32>().unwrap();
    let cube = orca_mesh::its_make_cube(x.into(), y.into(), z.into());
    let mut faces = cube.indices().to_vec();
    if mode & 4 != 0 {
        faces.pop();
    }
    if mode & 8 != 0 {
        faces.push(faces[0]);
    }
    let flags: Vec<_> = (0..faces.len()).map(|i| ((mask >> (2 * i)) & 3) as u8).collect();
    let input = IndexedTriangleSet::new(cube.vertices().to_vec(), faces).unwrap();
    let settings = Refinement {
        target,
        border,
        minimum,
        chord_tolerance,
        color_edge,
        max_triangles,
        split_multi_crossings: mode & 2 != 0,
        height: Some(&|p, n| {
            if mode & 1 != 0 { if p[0] + p[1] > 5. { 2. } else { 0. } } else { p[0] * p[1] * 0.02 + n[2] * 0.125 }
        }),
        color: Some(&|p, n| i32::from(p[2] + n[0] > 4.)),
    };
    let (mesh, source) = subdivide_adaptive(&input, &flags, &settings, |_| true).unwrap();
    let mut out = format!("{:x} {:x}", mesh.vertices().len(), mesh.indices().len());
    for v in mesh.vertices().iter().flatten() {
        write!(out, " {:x}", v.to_bits()).unwrap();
    }
    for i in mesh.indices().iter().flatten().chain(&source) {
        write!(out, " {i:x}").unwrap();
    }
    out
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference_adaptive() {
    let input = include_str!("../../../oracle/edit/adaptive.txt");
    let expected = include_str!("../../../oracle/edit/adaptive_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
