use orca_geometry::{Transformation, Vec3f};
use orca_mesh::{Axis, IndexedTriangleSet, TriangleMesh};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn bits(out: &mut String, v: f32) {
    write!(out, "{:x} ", v.to_bits()).unwrap()
}
fn vector(out: &mut String, v: Vec3f) {
    for x in v {
        bits(out, x)
    }
}
fn dump(out: &mut String, mesh: &IndexedTriangleSet) {
    write!(out, "{} {} ", mesh.vertices().len(), mesh.indices().len()).unwrap();
    for &p in mesh.vertices() {
        vector(out, p)
    }
    for i in mesh.indices().iter().flatten() {
        write!(out, "{i} ").unwrap()
    }
}
fn stats(out: &mut String, mesh: &TriangleMesh) {
    let s = mesh.stats();
    vector(out, s.min);
    vector(out, s.max);
    vector(out, s.size);
    bits(out, s.volume);
    write!(
        out,
        "{} {} {} ",
        s.number_of_facets, s.number_of_parts, s.open_edges
    )
    .unwrap()
}
fn replay(row: &str) -> String {
    let mut input = row.split_ascii_whitespace();
    let n: usize = input.next().unwrap().parse().unwrap();
    let m: usize = input.next().unwrap().parse().unwrap();
    let vertices = (0..n)
        .map(|_| {
            std::array::from_fn(|_| {
                f32::from_bits(u32::from_str_radix(input.next().unwrap(), 16).unwrap())
            })
        })
        .collect();
    let faces = (0..m)
        .map(|_| std::array::from_fn(|_| input.next().unwrap().parse().unwrap()))
        .collect();
    let mut mesh = IndexedTriangleSet::new(vertices, faces).unwrap();
    let mut out = String::new();
    bits(&mut out, mesh.volume());
    bits(&mut out, mesh.average_edge_length());
    for i in 0..m {
        vector(&mut out, mesh.face_normal(i))
    }
    write!(
        out,
        "{} {} {} ",
        mesh.merge_vertices(),
        mesh.remove_degenerate_faces(),
        mesh.compactify_vertices()
    )
    .unwrap();
    dump(&mut out, &mesh);
    for i in mesh.face_neighbors().iter().flatten() {
        write!(out, "{} ", i.map_or(-1, |i| i as isize)).unwrap()
    }
    let parts = mesh.split();
    write!(out, "{} ", parts.len()).unwrap();
    for part in parts {
        dump(&mut out, &part)
    }
    let mut object = TriangleMesh::new(mesh);
    stats(&mut out, &object);
    object.scale([1.25, 2.75, 0.75]);
    object.translate([3., -5., 7.]);
    object.rotate(0.315, Axis::Z);
    let tf = Transformation {
        matrix: [
            [-1.3, 0.4, 0.1, 0.31],
            [0.2, 0.83, 0.11, -0.37],
            [0.33, 0.03, 1.7, 0.2],
        ],
    };
    object.transform(tf, true);
    stats(&mut out, &object);
    dump(&mut out, object.its());
    for hull in [
        object.convex_hull(Default::default()),
        object
            .its()
            .convex_hull_2d_above(tf, 0.25, Default::default()),
    ] {
        write!(out, "{} ", hull.points.len()).unwrap();
        for p in hull.points {
            write!(out, "{} {} ", p.x, p.y).unwrap()
        }
    }
    out.push_str("end");
    out
}
fn main() {
    for line in io::stdin().lock().lines() {
        println!("{}", replay(&line.unwrap()))
    }
}
#[test]
fn upstream() {
    let cases = include_str!("../../../oracle/mesh/cases.txt");
    let expected = include_str!("../../../oracle/mesh/expected.txt");
    assert_eq!(cases.lines().count(), expected.lines().count());
    for (i, (row, want)) in cases.lines().zip(expected.lines()).enumerate() {
        assert_eq!(replay(row), want, "case {i}")
    }
}
