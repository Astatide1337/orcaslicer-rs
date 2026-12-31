use std::fmt::Write;
fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [x, y, z] = std::array::from_fn(|_| fields.next().unwrap().parse::<f64>().unwrap());
    let path = fields.next().unwrap();
    let mesh = if matches!(path, "arc" | "open") {
        let n = x as usize;
        let mut number = || fields.next().unwrap().parse::<f32>().unwrap();
        let mut vertices: Vec<_> = (0..n).map(|_| [number(), number(), 0.]).collect();
        for i in 0..n {
            let [a, b, _] = vertices[i];
            vertices.push([a, b, y as f32]);
        }
        let mut faces = vec![];
        for i in 1..n - 1 {
            faces.extend([[0, i + 1, i], [n, n + i, n + i + 1]]);
        }
        for i in 0..n - usize::from(path == "open") {
            let j = (i + 1) % n;
            faces.extend([[i, j, n + j], [i, n + j, n + i]]);
        }
        orca_mesh::IndexedTriangleSet::new(vertices, faces).unwrap()
    } else if matches!(path, "c" | "r") {
        orca_mesh::its_make_cylinder(x, y, std::f64::consts::TAU / z)
    } else if matches!(path, "-" | "+") {
        orca_mesh::its_make_cube(x, y, z)
    } else {
        let Ok(m) = orca_mesh::TriangleMesh::read_stl_file(path, true) else { return "load-error".into() };
        m.its().clone()
    };
    let patches = orca_edit::measure::patches(&mesh, |_, _| true).unwrap();
    if matches!(path, "+" | "r") {
        use orca_edit::measure::{Picked, pick};
        let face = fields.next().unwrap().parse().unwrap();
        let only = fields.next().unwrap() == "1";
        let mut read = || fields.next().unwrap().parse().unwrap();
        let p = std::array::from_fn(|_| read());
        let world = orca_geometry::Transformation { matrix: std::array::from_fn(|_| std::array::from_fn(|_| read())) };
        let (t, a, b, v) = match pick(&patches, face, p, world, only).unwrap() {
            None => return "none".into(),
            Some(Picked::Point(p)) => (1, p, [0.; 3], 0.),
            Some(Picked::Edge([a, b], _)) => (2, a, b, 0.),
            Some(Picked::Circle { center, normal, radius }) => (4, center, normal, radius),
            Some(Picked::Plane { index, origin, normal, .. }) => (8, normal, origin, index as f64 + 0.0001),
        };
        let mut out = t.to_string();
        for n in a.into_iter().chain(b).chain([v]) {
            write!(out, " {:x}", n.to_bits()).unwrap()
        }
        return out;
    }
    let mut out = format!("{:x}", patches.len());
    for (i, p) in patches.into_iter().enumerate() {
        out.push_str(" f");
        for f in p.facets {
            write!(out, " {f:x}").unwrap()
        }
        {
            let orca_edit::measure::Boundary { origin: center, features, .. } = p.boundary.unwrap();
            let mut feature = |t, a: [f64; 3], b: [f64; 3], v: f64, extra: Option<[f64; 3]>| {
                write!(out, " t{t}").unwrap();
                for n in a.into_iter().chain(b).chain([v]).chain(extra.into_iter().flatten()) {
                    write!(out, " {:x}", n.to_bits()).unwrap()
                }
            };
            for f in features {
                use orca_edit::measure::Outline;
                match f {
                    Outline::Circle(c, r) => feature(4, c, p.normal, r, None),
                    Outline::Edge([a, b], extra) => feature(2, a, b, 0., extra),
                }
            }
            feature(8, p.normal, center, i as f64 + 0.0001, None);
        }
    }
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
fn reference_planes() {
    let input = include_str!("../../../oracle/edit/planes.txt");
    let expected = include_str!("../../../oracle/edit/planes_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
