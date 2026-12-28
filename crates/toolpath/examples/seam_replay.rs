use orca_geometry::*;
use orca_toolpath::*;
use std::{fmt::Write, io};
fn path(out: &mut String, p: &ExtrusionPath) {
    write!(out, " {} {}", p.role as u8, p.polyline.points.len()).unwrap();
    for q in &p.polyline.points {
        write!(out, " {} {} {}", q.x, q.y, q.z).unwrap()
    }
}
fn slopes(out: &mut String, ps: &[ExtrusionPathSloped]) {
    write!(out, " {}", ps.len()).unwrap();
    for p in ps {
        path(out, &p.path);
        for s in [p.begin, p.end] {
            write!(out, " {:x} {:x}", s.z_ratio.to_bits(), s.e_ratio.to_bits()).unwrap()
        }
    }
}
fn replay(line: &str) -> String {
    let mut input = line.split_whitespace();
    macro_rules! read {
        () => {
            input.next().unwrap().parse().unwrap()
        };
    }
    let w = read!();
    let h = read!();
    let q = Point::new(read!(), read!());
    let kind: u8 = read!();
    let prefer = input.next() == Some("1");
    let corners = [(0, 0), (w, 0), (w, h), (0, h), (0, 0)].map(|(x, y)| Point3::new(x, y, 0));
    let mut l = ExtrusionLoop::default();
    for i in 0..4 {
        if i == 0 || kind != 0 {
            let role = match kind {
                2 if i == 1 => ExtrusionRole::OverhangPerimeter,
                1 => ExtrusionRole::Perimeter,
                _ => ExtrusionRole::ExternalPerimeter,
            };
            l.paths.push(ExtrusionPath::new(Polyline3::new(vec![corners[i]]), role, 0.09, 0.45, 0.2))
        }
        l.paths.last_mut().unwrap().polyline.points.push(corners[i + 1]);
    }
    let s = Scale::Standard;
    l.split_at(q, prefer, s.scale(0.001), s);
    let mut out = format!("{} {}", l.is_smooth(2., 0.4, s) as u8, l.paths.len());
    for p in &l.paths {
        path(&mut out, p)
    }
    let mut slope = ExtrusionLoopSloped::new(&mut l.paths, read!(), read!(), read!(), read!(), s);
    slope.clip_slope(read!(), s);
    slopes(&mut out, &slope.starts);
    write!(out, " {}", slope.paths.len()).unwrap();
    for p in &slope.paths {
        path(&mut out, p)
    }
    slopes(&mut out, &slope.ends);
    out
}
fn main() {
    for line in io::stdin().lines() {
        println!("{}", replay(&line.unwrap()))
    }
}
#[test]
fn fixtures() {
    let mut answers = include_str!("../tests/seam_answers.txt").lines();
    for line in include_str!("../tests/seam_requests.txt").lines() {
        assert_eq!(replay(line), answers.next().unwrap())
    }
    assert_eq!(answers.next(), None);
}
