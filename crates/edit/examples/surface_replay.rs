use orca_edit::emboss::surface::{SurfaceCut, cut_surface};
use orca_geometry::{ExPolygon, Point, Polygon};
use orca_mesh::IndexedTriangleSet;
use std::fmt::Write;

fn from_patch(input: &str) -> SurfaceCut {
    let mut it = input.split_whitespace();
    let n = it.next().unwrap().parse::<usize>().unwrap();
    let m = it.next().unwrap().parse::<usize>().unwrap();
    let vertices = (0..n)
        .map(|_| std::array::from_fn(|_| f32::from_bits(u32::from_str_radix(it.next().unwrap(), 16).unwrap())))
        .collect();
    let faces = (0..m).map(|_| std::array::from_fn(|_| it.next().unwrap().parse().unwrap())).collect();
    assert_eq!(it.next(), Some("c"));
    let mut number = || it.next().unwrap().parse::<usize>().unwrap();
    let contours = (0..number()).map(|_| (0..number()).map(|_| number()).collect()).collect();
    SurfaceCut { mesh: IndexedTriangleSet::new(vertices, faces).unwrap(), contours }
}

fn replay(line: &str) -> String {
    let (input, patch) = line.split_once(" | ").map_or((line, None), |(a, b)| (a, Some(b)));
    let mut it = input.split_whitespace();
    let negative = it.next().unwrap() == "1";
    let h = it.next().unwrap().parse().unwrap();
    let depth = it.next().unwrap().parse().unwrap();
    let cut = if let Some(patch) = patch {
        from_patch(patch)
    } else {
        let n = it.next().unwrap().parse::<usize>().unwrap();
        let mut number = || it.next().unwrap().parse().unwrap();
        let contour = Polygon::new((0..n).map(|_| Point::new(number(), number())).collect());
        let mesh = IndexedTriangleSet::new(
            vec![[-20., -20., 0.], [20., -20., 0.], [20., 20., h], [-20., 20., 0.]],
            vec![[0, 1, 2], [0, 2, 3]],
        )
        .unwrap();
        cut_surface(&[ExPolygon { contour, holes: vec![] }], 0.001, [0., 0.], &mesh, |_, _| true).unwrap()
    };
    let mesh = cut.model(depth, negative).unwrap();
    let mut out = format!("{} {}", mesh.vertices().len(), mesh.indices().len());
    for x in mesh.vertices().iter().flatten() {
        write!(out, " {:x}", x.to_bits()).unwrap()
    }
    for i in mesh.indices().iter().flatten() {
        write!(out, " {i}").unwrap()
    }
    out
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference_cut2model() {
    let input = include_str!("../../../oracle/edit/surface.txt");
    let expected = include_str!("../../../oracle/edit/surface_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        let (patch, model) = answer.split_once(" m ").unwrap();
        assert_eq!(replay(&format!("{line} | {patch}")), model, "{line}");
    }
}
