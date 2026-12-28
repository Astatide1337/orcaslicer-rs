use orca_config::{DynamicConfig, bed::get_shared_poly, static_config::PrintConfig};
use orca_geometry::{ExPolygon, Line, Point, Polygon, Scale};
use std::{
    fmt::Write,
    io::{self, BufRead},
};

fn ring(s: &mut String, pts: &[Point]) {
    write!(s, "{} ", pts.len()).unwrap();
    for p in pts {
        write!(s, "{} {} ", p.x, p.y).unwrap();
    }
}
fn replay(row: &str) -> String {
    let mut fields = row.split_ascii_whitespace();
    let n = fields.next().unwrap().parse::<usize>().unwrap();
    let mut read = || {
        (0..fields.next().unwrap().parse::<usize>().unwrap())
            .map(|_| std::array::from_fn(|_| fields.next().unwrap().parse().unwrap()))
            .collect::<Vec<[f64; 2]>>()
    };
    let cfg = PrintConfig {
        printable_area: read(),
        bed_exclude_area: read(),
        extruder_printable_area: (0..n).map(|_| read()).collect(),
        ..Default::default()
    };
    let dynamic = DynamicConfig::from_static(&cfg);
    let mut s = String::new();
    let areas = &cfg.extruder_printable_area;
    ring(&mut s, &get_shared_poly(areas, &cfg.printable_area).points);
    for share in [false, true] {
        let bed = cfg.get_bed_shape(share);
        assert_eq!(bed, dynamic.get_bed_shape_with_share(share));
        ring(&mut s, &bed);
        ring(&mut s, &cfg.get_bed_shape_with_excluded_area(share).points);
    }
    let poly =
        |pts: &Vec<[f64; 2]>| Polygon::new(pts.iter().map(|&[x, y]| Point::new_scale(Scale::Standard, x, y)).collect());
    let a = ExPolygon {
        contour: poly(&cfg.printable_area),
        holes: areas.iter().take(1).filter(|p| p.len() >= 3).map(poly).collect(),
    };
    let b = ExPolygon { contour: poly(&cfg.bed_exclude_area), holes: vec![] };
    let line = b.contour.split_at_index(0).unwrap();
    for v in [
        a.overlaps(&b),
        b.overlaps(&a),
        a.contour.overlaps(std::slice::from_ref(&b.contour)),
        a.contains_polyline(&line),
        a.contains_polylines(std::slice::from_ref(&line)),
        a.contains_line(Line::new(line.points[0], line.points[1])),
    ] {
        s.push(if v { '1' } else { '0' });
    }
    let simplified = a.contour.simplify(10000.);
    write!(s, " {} ", simplified.len()).unwrap();
    for p in simplified {
        ring(&mut s, &p.points);
    }
    s.push_str("end");
    s
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!("{}", replay(&row?));
    }
    Ok(())
}
#[test]
fn regions() {
    let actual =
        include_str!("../../../oracle/geometry/regions.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(actual, include_str!("../../../oracle/geometry/regions_expected.txt").trim());
}
