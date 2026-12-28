use orca_geometry::*;
use orca_mesh::IndexedTriangleSet;
use orca_model::{ModelObject, ModelVolumeType};
use orca_slices::painting::*;
use std::{fmt::Write, io};
fn replay(line: &str) -> String {
    let mut it = line.split_whitespace();
    let fuzzy = it.next().unwrap() == "1";
    let n = it.next().unwrap().parse::<usize>().unwrap();
    let count = it.next().unwrap().parse::<usize>().unwrap();
    let shell = it.next().unwrap().parse().unwrap();
    let max_width = it.next().unwrap().parse().unwrap();
    let interlocking_depth = it.next().unwrap().parse().unwrap();
    let mut vertices = vec![];
    let mut indices = vec![];
    let mut points = vec![];
    for i in 0..n {
        let x = it.next().unwrap().parse().unwrap();
        let y = it.next().unwrap().parse().unwrap();
        points.push(Point::new(x, y));
        for z in [0., count as f64 * 0.2] {
            vertices.push([(x as f64 * 1e-6) as f32, (y as f64 * 1e-6) as f32, z as f32]);
        }
        let (a, b) = (i * 2, (i + 1) % n * 2);
        indices.extend([[a, b, b + 1], [a, b + 1, a + 1]]);
    }
    for i in 1..n - 1 {
        indices.extend([[0, i * 2 + 2, i * 2], [1, i * 2 + 1, i * 2 + 3]])
    }
    let mesh = IndexedTriangleSet::new(vertices, indices).unwrap();
    let mut object = ModelObject::default();
    let v = object.add_volume(mesh.clone(), ModelVolumeType::ModelPart);
    v.mesh = mesh.into();
    v.transform = Transformation::default();
    let paint = if fuzzy { &mut v.fuzzy_skin_facets } else { &mut v.mmu_segmentation_facets };
    for (i, c) in it.enumerate() {
        if c != "0" {
            assert!(paint.set_triangle_from_string(i, if c == "1" { "4" } else { "8" }));
        }
    }
    let slices = [ExPolygon { contour: Polygon::new(points), holes: vec![] }];
    let layers: Vec<_> = (0..count)
        .map(|i| Layer {
            slice_z: 0.2 * i as f64 + 0.1,
            print_z: 0.2 * (i + 1) as f64,
            height: 0.2,
            regions: vec![Region {
                slices: &slices,
                outer_wall_filament_id: 1,
                outer_wall_width: 0.45,
                gap_infill_speed: 1.,
                top_layers: shell,
                bottom_layers: shell,
            }],
        })
        .collect();
    let input = Painting {
        layers: &layers,
        volumes: &object.volumes,
        centered: Transformation::default(),
        filaments: 2,
        max_width,
        interlocking_depth,
        interlocking_beam: false,
        scale: Scale::Standard,
    };
    let regions = if fuzzy {
        fuzzy_skin_segmentation_by_painting(&input)
    } else {
        multi_material_segmentation_by_painting(&input)
    };
    let mut out = String::new();
    for result in regions.into_iter().flatten() {
        write!(out, " E{}", result.len()).unwrap();
        for poly in result {
            write!(out, " ({}", poly.holes.len()).unwrap();
            for ring in std::iter::once(poly.contour).chain(poly.holes) {
                write!(out, " {}", ring.points.len()).unwrap();
                for p in ring.points {
                    write!(out, " {} {}", p.x, p.y).unwrap();
                }
            }
            out.push(')');
        }
    }
    out
}
fn main() {
    for line in io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference() {
    for line in include_str!("../tests/painting.txt").lines() {
        let (input, expected) = line.split_once('\t').unwrap();
        assert_eq!(replay(input), expected);
    }
}
