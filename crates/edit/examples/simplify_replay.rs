use std::fmt::Write;
fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [x, y, z, n, target, error] = std::array::from_fn(|_| fields.next().unwrap().parse::<f64>().unwrap());
    let path = fields.next().unwrap();
    let mesh = if path != "-" {
        let Ok(m) = orca_mesh::TriangleMesh::read_stl_file(path, true) else { return "load-error".into() };
        m.its().clone()
    } else if n > 0. {
        orca_mesh::its_make_cylinder(x, y, std::f64::consts::TAU / n)
    } else {
        orca_mesh::its_make_cube(x, y, z)
    };
    let (mesh, error) = orca_edit::simplify_mesh(&mesh, target as usize, error as f32, |_, _| true).unwrap();
    let mut out = format!("{:x} {} {} ", error.to_bits(), mesh.vertices().len(), mesh.indices().len());
    for x in mesh.vertices().iter().flatten() {
        write!(out, "{:x} ", x.to_bits()).unwrap();
    }
    for i in mesh.indices().iter().flatten() {
        write!(out, "{i} ").unwrap();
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
fn reference_simplify() {
    let input = include_str!("../../../oracle/edit/simplify.txt");
    let expected = include_str!("../../../oracle/edit/simplify_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
