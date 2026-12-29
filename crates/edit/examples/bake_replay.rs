use orca_edit::bake::subdivide;
use orca_mesh::IndexedTriangleSet;
use std::io::BufRead;
fn main() {
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let mut words = line.split_whitespace();
        let mask = words.next().unwrap().parse::<i32>().unwrap();
        let cap = words.next().unwrap().parse().unwrap();
        let fast = words.next() == Some("1");
        let len = words.next().unwrap().parse().unwrap();
        let p = (0..4).map(|_| [0; 3].map(|_| words.next().unwrap().parse().unwrap())).collect();
        let m = IndexedTriangleSet::new(p, vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]]).unwrap();
        let flags = if mask < 0 { vec![] } else { (0..4).map(|i| mask & (1 << i) != 0).collect() };
        let mut r = subdivide(&m, len, &flags, fast, cap, |_| true).unwrap();
        if std::env::args().nth(1).as_deref() == Some("pipeline") {
            r = orca_edit::bake::pipeline(
                &m,
                &flags,
                len,
                cap,
                orca_edit::bake::Displace {
                    bottom_angle: 0.,
                    blend_iterations: 2,
                    min_z: m.vertices().iter().map(|v| v[2]).fold(f32::MAX, f32::min),
                    ..Default::default()
                },
                |p, n, b| p[0] * 0.01 + n[1] * 0.15 + b[2] * 0.1 + 0.5,
                || true,
            )
            .unwrap();
        } else if std::env::args().nth(1).as_deref() == Some("decimate") {
            r.decimate(r.parent.len() / 2, fast, 0.005, &[], &r.parent.clone(), |_| true).unwrap();
        } else if std::env::args().nth(1).as_deref() == Some("regularize") {
            r.regularize(len, fast);
        } else if std::env::args().len() > 1 {
            r.displace(
                orca_edit::bake::Displace {
                    symmetric: fast,
                    no_downward: mask & 1 != 0,
                    top_angle: if mask & 2 != 0 { 45. } else { 0. },
                    blend_iterations: (mask & 3) as u8,
                    ..Default::default()
                },
                |p, n, b| p[0] * 0.01 + n[1] * 0.15 + b[2] * 0.1 + 0.5,
            )
        }
        print!("@{}", u8::from(r.capped));
        for f in r.parent {
            print!(" {f}")
        }
        for v in r.positions.iter().chain(&r.normals).flatten().chain(&r.excluded) {
            print!(" {}", v.to_bits())
        }
        println!();
    }
}
