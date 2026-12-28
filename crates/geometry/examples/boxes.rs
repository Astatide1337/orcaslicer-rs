use orca_geometry::{MinAreaBoundingBox, Point};
use std::io::{self, BufRead};
fn replay(row: &str) -> String {
    let mut t = row.split_ascii_whitespace();
    let n: usize = t.next().unwrap().parse().unwrap();
    let mut val = || t.next().unwrap().parse().unwrap();
    let pts: Vec<_> = (0..n).map(|_| Point::new(val(), val())).collect();
    let b = MinAreaBoundingBox::from_convex(&pts).unwrap();
    let mut s = format!(
        "{} {} {:x} {:x} {:x} {:x} {:x} ",
        b.axis.x,
        b.axis.y,
        b.angle_to_x().to_bits(),
        b.width().to_bits(),
        b.height().to_bits(),
        (b.width() * 1e-6).to_bits(),
        (b.height() * 1e-6).to_bits()
    );
    use std::fmt::Write;
    let mut ring: Vec<_> = pts.iter().map(|p| [p.x as f64, p.y as f64]).collect();
    if !orca_geometry::Polygon::new(pts).is_counter_clockwise() {
        ring.reverse();
    }
    let chains = orca_geometry::ConvexChains::new(&ring);
    for chain in [chains.bottom(), chains.top()] {
        for v in chain {
            write!(s, "{} ", ring.iter().position(|p| p == v).unwrap()).unwrap();
        }
        s.push_str("| ");
    }
    for p in ring {
        for m in [0., 0.99, 1., 1.01] {
            s.push(if chains.contains(p.map(|x| x * m)) { '1' } else { '0' });
        }
    }
    s + "end"
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?));
    }
    Ok(())
}
#[test]
fn boxes() {
    let actual = include_str!("../../../oracle/geometry/boxes.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/boxes_expected.txt").trim());
}
