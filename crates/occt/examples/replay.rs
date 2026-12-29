use std::io::{self, BufRead};
fn main() {
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let mut tokens = line.split_whitespace().skip(1).filter_map(|s| s.parse().ok());
        let points: Vec<_> = std::iter::from_fn(|| Some([tokens.next()?, tokens.next()?])).collect();
        match orca_occt::triangulate(&points) {
            Some(tris) => {
                for (id, [a, b, c]) in tris {
                    print!("{id}:{a},{b},{c} ")
                }
            }
            None => print!("error"),
        }
        println!()
    }
}
