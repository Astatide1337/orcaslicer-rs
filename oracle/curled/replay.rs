use orca_geometry::*;
use orca_slicer::print::{Layer, LayerRegion, curled::estimate_malformations};
use orca_toolpath::*;
use std::fmt::Write;
fn run(input: &str) -> String {
    let mut out = String::new();
    for line in input.lines() {
        let mut it = line.split_whitespace().map(|s| s.parse::<i64>().unwrap());
        let mut next = || it.next().unwrap();
        let count = next();
        let height = next() as f64 / 1000.;
        let mut layers = vec![];
        for _ in 0..count {
            let mut pts: Vec<_> = (0..next()).map(|_| Point::new(next(), next())).collect();
            let mut r = LayerRegion::default();
            let p = Polyline3::from_polyline(&Polyline::new(pts.clone()), 0);
            r.perimeters.entities.push(ExtrusionEntity::Path(ExtrusionPath::new(
                p,
                ExtrusionRole::ExternalPerimeter,
                0.,
                0.45,
                height as f32,
            )));
            if pts.first() == pts.last() {
                pts.pop();
            }
            layers.push(Layer {
                height,
                regions: vec![r],
                lslices: vec![ExPolygon { contour: Polygon::new(pts), holes: vec![] }],
                ..Layer::default()
            });
        }
        estimate_malformations(&mut layers, Scale::Standard, |_, _| Ok(0.45)).unwrap();
        for l in layers {
            write!(out, " {}", l.curled_lines.len()).unwrap();
            for c in l.curled_lines {
                let Line { a, b } = c.line;
                write!(out, " {} {} {} {} {}", a.x, a.y, b.x, b.y, c.height.to_bits()).unwrap()
            }
        }
        out.push('\n')
    }
    out
}
fn main() {
    print!("{}", run(&std::io::read_to_string(std::io::stdin()).unwrap()))
}
#[test]
fn fixture() {
    assert_eq!(run(include_str!("cases.in")), include_str!("cases.out"))
}
