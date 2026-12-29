use std::io::{self, BufRead};
fn main() {
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let mut tokens = line.split_whitespace().skip(1).filter_map(|s| s.parse().ok());
        if line.starts_with("0 ") {
            let v: Vec<f64> = tokens.collect();
            if let [r, a, b, chord, angle] = v.as_slice() {
                let params = orca_occt::Deflection { chord: *chord, angle: *angle };
                for value in params.arc(*r, [*a, *b]).unwrap_or_default().iter().flatten() {
                    print!("{:016x} ", value.to_bits())
                }
            }
            println!();
            continue;
        }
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
