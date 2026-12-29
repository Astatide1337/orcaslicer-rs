#[path = "../../crates/gui/src/ramming/chart.rs"]
mod chart;

/// Lines of a parameter text followed by the actions `t ms`, `p x y level`, `d x y` and `r`.
fn main() {
    for line in std::io::stdin().lines().map(Result::unwrap) {
        let mut parts = line.split('\t');
        let mut c = chart::Chart::new(parts.next().unwrap());
        println!("{} {} {:?}", c.text(), c.volume as i32, c.line);
        for action in parts {
            let n: Vec<i32> = action[1..].split_whitespace().map(|v| v.parse().unwrap()).collect();
            match &action[..1] {
                "t" => c.set_time((f64::from(n[0]) * 0.001) as f32),
                "p" => c.press([n[0], n[1]], n[2] == 1),
                "d" => c.drag([n[0], n[1]]),
                _ => c.release(),
            }
            println!("{} {} {}", c.text(), c.volume as i32, (c.time * 1000.) as i32);
        }
    }
}
