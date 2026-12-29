use orca_edit::uv::{Island, Layout};
use orca_mesh::IndexedTriangleSet;
use std::io::BufRead;
fn main() {
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let mut words = line.split_whitespace().map(|x| x.parse::<f32>().unwrap());
        let mut next = || words.next().unwrap();
        let padding = next();
        let t = Island { offset: [next(), next()], rotation: next(), scale: next() };
        let p = (0..4).map(|_| [next(), next(), next()]).collect();
        let m = IndexedTriangleSet::new(p, vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]]).unwrap();
        let u = Layout::planar(&m, 0., padding).unwrap();
        print!("@{}", u.centers.len());
        for c in u.centers {
            for x in t.matrix(c).into_iter().flatten() {
                print!(" {}", x.to_bits())
            }
        }
        for (i, [x, y]) in u.uvs.into_iter().enumerate() {
            print!(" {} {} {} {}", x.to_bits(), y.to_bits(), u.vertex[i], u.chart[i])
        }
        for x in u.triangles.into_iter().flatten().chain(u.faces).chain(u.boundary.into_iter().flatten()) {
            print!(" {x}")
        }
        println!();
    }
}
