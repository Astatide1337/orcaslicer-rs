use std::io::BufRead;
fn main() {
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let mut fields = line.split_whitespace();
        let k = fields.next().unwrap().parse().unwrap();
        let [x, y, z] = [0; 3].map(|_| fields.next().unwrap().parse().unwrap());
        let mesh = orca_mesh::IndexedTriangleSet::new(
            vec![[0.; 3], [x, 0., 0.], [0., y, 0.], [0., 0., z]],
            vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
        )
        .unwrap();
        let colors = [0; 4].map(|_| [0; 3].map(|_| fields.next().unwrap().parse().unwrap()));
        let (palette, ids) = orca_project::color::cluster(&colors, k).unwrap();
        let (out, ids) = orca_project::color_split::split(&mesh, &ids).unwrap();
        print!("@{}", out.vertices().len());
        for v in out.vertices().iter().flatten() {
            print!(" {}", v.to_bits());
        }
        for (&[a, b, c], i) in out.indices().iter().zip(ids) {
            let [r, g, t] = palette[i];
            print!(" {a} {b} {c} {r} {g} {t}");
        }
        println!();
    }
}
