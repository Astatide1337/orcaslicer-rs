use orca_arachne::Junction;
use orca_config::{
    enums::{ConfigEnum, FuzzySkinMode, FuzzySkinType, NoiseType},
    placeholder::Mt19937,
};
use orca_geometry::{Point, Scale};
use orca_perimeters::fuzzy::FuzzySkin;
use std::{fmt::Write, io};
fn replay(line: &str, rng: &mut Mt19937) -> String {
    let mut it = line.split_whitespace();
    macro_rules! read {
        () => {
            it.next().unwrap().parse().unwrap()
        };
    }
    let noise = NoiseType::from_i32(read!()).unwrap();
    let mode = FuzzySkinMode::from_i32(read!()).unwrap();
    let kind = FuzzySkinType::from_i32(read!()).unwrap();
    let closed = it.next() == Some("1");
    let cfg = FuzzySkin {
        noise,
        mode,
        kind,
        layer: read!(),
        distance: read!(),
        thickness: read!(),
        noise_scale: read!(),
        octaves: read!(),
        persistence: read!(),
        first_layer: false,
        ripples: 17,
        offset: 23.,
        layers_between: 3,
        scale: Scale::Standard,
    };
    let mut points: Vec<_> = (0..read!()).map(|_| Point::new(read!(), read!())).collect();
    let mut junctions: Vec<_> = points
        .iter()
        .enumerate()
        .map(|(i, &p)| Junction { p, width: 350000 + 20000 * i as i64, perimeter_index: i })
        .collect();
    if closed {
        junctions.push(junctions[0])
    }
    cfg.polyline(&mut points, closed, 0.83, rng);
    cfg.extrusion(&mut junctions, closed, 0.83, 0.2, rng);
    let mut out = String::new();
    for i in 0..4 {
        write!(out, "{}", cfg.should_fuzzify(i / 2, i % 2 == 1) as u8).unwrap()
    }
    write!(out, " {}", points.len()).unwrap();
    for p in points {
        write!(out, " {} {}", p.x, p.y).unwrap()
    }
    write!(out, " {}", junctions.len()).unwrap();
    for j in junctions {
        write!(out, " {} {} {} {}", j.p.x, j.p.y, j.width, j.perimeter_index).unwrap()
    }
    out
}
fn main() {
    let mut rng = Mt19937::new(42);
    for line in io::stdin().lines() {
        println!("{}", replay(&line.unwrap(), &mut rng))
    }
}
#[test]
fn reference() {
    let mut rng = Mt19937::new(42);
    for line in include_str!("../../../oracle/perimeters/fuzzy.tsv").lines() {
        let (input, out) = line.split_once('\t').unwrap();
        assert_eq!(replay(input, &mut rng), out);
    }
}
