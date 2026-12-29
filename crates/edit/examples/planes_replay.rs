use std::fmt::Write;
fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [x, y, z] = std::array::from_fn(|_| fields.next().unwrap().parse::<f64>().unwrap());
    let path = fields.next().unwrap();
    let mesh = if path == "-" {
        orca_mesh::its_make_cube(x, y, z)
    } else {
        let Ok(m) = orca_mesh::TriangleMesh::read_stl_file(path, true) else { return "load-error".into() };
        m.its().clone()
    };
    let patches = orca_edit::measure::patches(&mesh, |_, _| true).unwrap();
    let mut out = format!("{:x}", patches.len());
    for (i, p) in patches.into_iter().enumerate() {
        out.push_str(" f");
        for f in p.facets {
            write!(out, " {f:x}").unwrap()
        }
        if path == "-" {
            let (center, edges) = p.boundary.unwrap();
            let mut feature = |t, a: [f64; 3], b: [f64; 3], v: f64| {
                write!(out, " t{t}").unwrap();
                for n in a.into_iter().chain(b).chain([v]) {
                    write!(out, " {:x}", n.to_bits()).unwrap()
                }
            };
            for [a, b] in edges {
                feature(2, a, b, 0.)
            }
            feature(8, p.normal, center, i as f64 + 0.0001);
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
fn reference_planess() {
    let input = include_str!("../../../oracle/edit/planes.txt");
    let expected = include_str!("../../../oracle/edit/planes_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
