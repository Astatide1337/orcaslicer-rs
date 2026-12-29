use orca_project::color::{cluster, difference};
use std::io::BufRead;
fn main() {
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let mut fields = line.split_whitespace().map(|s| s.parse::<usize>().unwrap());
        let k = fields.next().unwrap();
        let n = fields.next().unwrap();
        let input: Vec<_> = (0..n).map(|_| [0; 3].map(|_| fields.next().unwrap() as u8)).collect();
        let (palette, ids) = cluster(&input, k).unwrap();
        print!("@{} {}", difference(input[0], input[n - 1]).to_bits(), palette.len());
        for v in palette.into_iter().flatten() {
            print!(" {v}");
        }
        for i in ids {
            print!(" {i}");
        }
        println!();
    }
}
