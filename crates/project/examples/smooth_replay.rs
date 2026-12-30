use orca_mesh::IndexedTriangleSet;
use std::io::BufRead;
fn main() {
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut it = line.split_whitespace();
        let mut read = || it.next().unwrap();
        let level = read().parse().unwrap();
        let n: usize = read().parse().unwrap();
        let m: usize = read().parse().unwrap();
        let v = (0..n).map(|_| std::array::from_fn(|_| read().parse().unwrap())).collect();
        let f = (0..m).map(|_| std::array::from_fn(|_| read().parse().unwrap())).collect();
        let mut ids: Vec<_> = (0..m).map(|_| read().parse().unwrap()).collect();
        let mesh = IndexedTriangleSet::new(v, f).unwrap();
        let sm = orca_project::color_smooth::smooth(&mesh, &mut ids, level);
        print!("@{}", sm.is_some() as usize);
        let result = sm.unwrap_or(mesh);
        for id in ids {
            print!(" {}", id)
        }
        for p in result.vertices().iter().flatten() {
            print!(" {}", p.to_bits())
        }
        for i in result.indices().iter().flatten() {
            print!(" {}", i)
        }
        println!();
    }
}
