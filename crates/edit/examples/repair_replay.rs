use std::fmt::Write;
fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [x, y, z, mode, face] = std::array::from_fn(|_| fields.next().unwrap().parse::<f64>().unwrap());
    let mesh = orca_mesh::its_make_cube(x, y, z);
    let mut points = mesh.vertices().to_vec();
    let mut faces = mesh.indices().to_vec();
    let i = face as usize;
    match mode as usize {
        1 => faces.push(faces[i]),
        2 => faces.push([0, 0, 1]),
        3 => faces[i].swap(0, 1),
        4 => {
            for f in &mut faces {
                f.swap(0, 1);
            }
        }
        5 => {
            faces.remove(i);
        }
        6 => {
            points.push(points[faces[i][0]]);
            faces[i][0] = points.len() - 1;
        }
        _ => {}
    }
    let mesh = orca_mesh::IndexedTriangleSet::new(points, faces).unwrap();
    let (m, s) = orca_edit::repair_mesh(&mesh, |_, _| true).unwrap();
    let mut out = format!("1 {} {} {} {} ", s.modified as u8, s.removed_triangles, s.reversed_shells, s.filled_holes);
    for x in m.vertices().iter().flatten() {
        write!(out, "{:x} ", x.to_bits()).unwrap();
    }
    for i in m.indices().iter().flatten() {
        write!(out, "{i}").unwrap();
    }
    out
}
fn replay_mesh(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [nv, nf]: [usize; 2] = std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
    let points = (0..nv).map(|_| std::array::from_fn(|_| fields.next().unwrap().parse().unwrap())).collect();
    let faces = (0..nf).map(|_| std::array::from_fn(|_| fields.next().unwrap().parse().unwrap())).collect();
    let mesh = orca_mesh::IndexedTriangleSet::new(points, faces).unwrap();
    let result = orca_edit::repair_mesh(&mesh, |_, _| true);
    let ok = result.is_ok();
    let (m, s) = result.unwrap_or((mesh, Default::default()));
    let mut out = format!(
        "{} {} {} {} {} {} {} {} {} {}",
        ok as u8,
        s.modified as u8,
        s.welded_vertices,
        s.removed_triangles,
        s.reversed_shells,
        s.filled_holes,
        s.removed_shells,
        s.fixed_intersections,
        m.vertices().len(),
        m.indices().len()
    );
    for x in m.vertices().iter().flatten() {
        write!(out, " {}", x.to_bits()).unwrap();
    }
    for i in m.indices().iter().flatten() {
        write!(out, " {i}").unwrap();
    }
    out
}

fn main() {
    let replay = if std::env::args().nth(1).as_deref() == Some("--mesh") { replay_mesh } else { replay };
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference_repair() {
    let input = include_str!("../../../oracle/edit/repair.txt");
    let expected = include_str!("../../../oracle/edit/repair_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
