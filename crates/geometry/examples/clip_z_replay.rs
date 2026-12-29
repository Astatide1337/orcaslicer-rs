use std::{
    cell::RefCell,
    io::{self, BufRead},
    rc::Rc,
};

use orca_clipper2::z::{ClipType, Path64, Paths64, Point64};
use orca_geometry::{
    ExPolygon, Polygon, ZFill, append_from_zpaths, clip_zpaths, expolygons_to_zpaths, from_zpath, from_zpaths,
    to_zpaths, track_z_intersection, z_area, zpoint_lower,
};

fn main() -> io::Result<()> {
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut values = line.split_whitespace().map(|part| part.parse::<i64>().unwrap());
        let operation = values.next().unwrap() as usize;
        let open = values.next() == Some(1);
        let preserve = values.next() == Some(1);
        let visit = values.next() == Some(1);
        let mut paths = || -> Paths64 {
            let count = values.next().unwrap();
            (0..count)
                .map(|_| {
                    let vertices = values.next().unwrap();
                    (0..vertices)
                        .map(|_| Point64::new_z(values.next().unwrap(), values.next().unwrap(), values.next().unwrap()))
                        .collect::<Path64>()
                })
                .collect()
        };
        let subject = paths();
        let clip = paths();
        let crossings = Rc::new(RefCell::new(Vec::new()));
        let report = crossings.clone();
        let callback: Option<ZFill> = visit.then(|| {
            let visitor = move |a: &Point64, b: &Point64, c: &Point64, d: &Point64, p: &mut Point64| {
                p.z = track_z_intersection([a.z, b.z, c.z, d.z], &mut crossings.borrow_mut());
            };
            Box::new(visitor) as ZFill
        });
        let result = match operation {
            4 => {
                let mut points = Vec::new();
                if !visit {
                    points = from_zpaths(&subject);
                } else if open {
                    append_from_zpaths::<true>(&subject, &mut points);
                } else {
                    append_from_zpaths::<false>(&subject, &mut points);
                }
                if preserve { to_zpaths::<true>(&points, 12) } else { to_zpaths::<false>(&points, 12) }
            }
            5 => {
                let holes: Vec<_> = clip.iter().map(|path| Polygon::new(from_zpath::<false>(path))).collect();
                let shapes: Vec<_> = subject
                    .iter()
                    .map(|path| ExPolygon { contour: Polygon::new(from_zpath::<false>(path)), holes: holes.clone() })
                    .collect();
                let mut label = -13;
                let paths = if open {
                    expolygons_to_zpaths::<true>(&shapes, &mut label)
                } else {
                    expolygons_to_zpaths::<false>(&shapes, &mut label)
                };
                report.borrow_mut().push((label, 0));
                paths
            }
            6 => {
                let mut sorted = subject;
                for path in &mut sorted {
                    path.sort_by(|a, b| {
                        if zpoint_lower(a, b) {
                            std::cmp::Ordering::Less
                        } else if zpoint_lower(b, a) {
                            std::cmp::Ordering::Greater
                        } else {
                            std::cmp::Ordering::Equal
                        }
                    });
                }
                sorted
            }
            _ => {
                let operation =
                    [ClipType::Intersection, ClipType::Union, ClipType::Difference, ClipType::Xor][operation];
                clip_zpaths(operation, &subject, open, &clip, callback, preserve)
            }
        };
        print!("{}", result.len());
        for path in result {
            print!("|{:x}", z_area(&path).to_bits());
            for point in path {
                print!(" {},{},{}", point.x, point.y, point.z);
            }
        }
        for &(a, b) in report.borrow().iter() {
            print!("#{a},{b}");
        }
        println!();
    }
    Ok(())
}
