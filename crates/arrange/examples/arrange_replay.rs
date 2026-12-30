use orca_arrange::*;
use orca_mesh::IndexedTriangleSet;
use std::{
    fmt::Write,
    io::{self, BufRead},
};

fn replay(line: &str) -> String {
    let mut words = line.split_whitespace();
    let kind = words.next().unwrap();
    let parallel = words.next() == Some("1");
    let mut out = "RESULT".to_string();
    macro_rules! next {
        () => {
            words.next().unwrap().parse().unwrap()
        };
    }
    if kind == "O" {
        let nv: usize = next!();
        let nf: usize = next!();
        let mesh = IndexedTriangleSet::new(
            (0..nv).map(|_| [next!(), next!(), next!()]).collect(),
            (0..nf).map(|_| [next!(), next!(), next!()]).collect(),
        )
        .unwrap();
        let log = std::sync::Mutex::new(String::new());
        let Ok(orientations) = orient(&[mesh], OrientParams { parallel, ..Default::default() }, |i| {
            write!(log.lock().unwrap(), " p{i}").unwrap()
        }) else {
            return "HULL_ERROR".into();
        };
        out.push_str(&log.into_inner().unwrap());
        let o = orientations[0];
        let m = o.rotation.matrix;
        for v in o
            .orientation
            .into_iter()
            .chain(o.axis)
            .chain(o.euler_angles)
            .chain([o.angle])
            .chain((0..3).flat_map(|j| m.map(|r| r[j])))
        {
            write!(out, " {:x}", v.to_bits()).unwrap();
        }
    } else {
        use orca_geometry::{BoundingBox, Point, Polygon};
        let allow_rotations = words.next() == Some("1");
        let w: i64 = next!();
        let h: i64 = next!();
        let n: usize = next!();
        let fixed_count: i32 = next!();
        let k = fixed_count.unsigned_abs() as usize;
        let mut items: Vec<_> = (0..n + k)
            .map(|i| {
                let mut a = ArrangePolygon {
                    priority: next!(),
                    inflation: next!(),
                    translation: Point::new(next!(), next!()),
                    bed_idx: 0,
                    extrude_ids: vec![1],
                    is_virt_object: i >= n,
                    is_bed_exclusion: i >= n && fixed_count < 0,
                    ..Default::default()
                };
                let count: usize = next!();
                a.poly.contour = Polygon::new((0..count).map(|_| Point::new(next!(), next!())).collect());
                a
            })
            .collect();
        let fixed = items.split_off(n);
        let bed = match kind {
            "B" => Bed::Box(BoundingBox::new(Point::default(), Point::new(w, h))),
            "C" => Bed::Circle(Point::new(w / 2, h / 2), (w / 2) as f64),
            "I" => Bed::Infinite(Point::default()),
            "P" => Bed::Irregular(Polygon::new(vec![
                Point::default(),
                Point::new(w, 0),
                Point::new(w, h / 2),
                Point::new(w / 2, h),
                Point::new(0, h),
            ])),
            _ => panic!(),
        };
        struct Log<'a>(&'a mut String);
        impl Callbacks for Log<'_> {
            fn progress(&mut self, n: usize, name: &str) {
                write!(self.0, " p{n}{name}").unwrap();
            }
            fn on_packed(&mut self, a: &ArrangePolygon) {
                emit(self.0, a);
                write!(self.0, " pr{}", a.priority).unwrap();
            }
        }
        fn emit(out: &mut String, a: &ArrangePolygon) {
            write!(
                out,
                " a{} {} {} {} {:x}",
                a.itemid,
                a.bed_idx,
                a.translation.x,
                a.translation.y,
                a.rotation.to_bits()
            )
            .unwrap();
        }
        arrange(
            &mut items,
            &fixed,
            &bed,
            &ArrangeParams { parallel, allow_rotations, ..Default::default() },
            &mut Log(&mut out),
        );
        out.push_str(" |");
        for a in &items {
            emit(&mut out, a);
        }
    }
    out
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("models") {
        return models();
    }
    for line in io::stdin().lock().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
fn models() {
    use orca_mesh::{TriangleMesh, obj::load_obj};
    for path in io::stdin().lock().lines().map_while(Result::ok) {
        let mesh = if path.to_ascii_lowercase().ends_with(".obj") {
            load_obj(&path).ok().map(|x| x.0)
        } else {
            TriangleMesh::read_stl_file(&path, true).ok().or_else(|| {
                let mut bytes = std::fs::read(&path).ok()?;
                if bytes.contains(&10) {
                    return None;
                }
                for v in &mut bytes {
                    if *v == 13 {
                        *v = 10;
                    }
                }
                TriangleMesh::from_stl_bytes(&bytes, true, 80).ok()
            })
        };
        let Some(mesh) = mesh else {
            panic!("load error {path}");
        };
        let its = mesh.its();
        if its.indices().is_empty() {
            panic!("empty {path}");
        }
        let mut line = format!("O 0 {} {}", its.vertices().len(), its.indices().len());
        for x in its.vertices().iter().flatten() {
            write!(line, " {x}").unwrap();
        }
        for x in its.indices().iter().flatten() {
            write!(line, " {x}").unwrap();
        }
        println!("{line}");
        let hull = mesh.convex_hull(orca_geometry::Scale::Standard);
        if hull.points.len() >= 3 {
            let mut line = format!("B 0 1 256000000 256000000 1 0 0 0 0 0 {}", hull.points.len());
            for v in hull.points {
                write!(line, " {} {}", v.x, v.y).unwrap();
            }
            println!("{line}");
        }
    }
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference_cases() {
    for (i, line) in include_str!("../fixtures.txt").lines().enumerate() {
        let (case, expected) = line.split_once('\t').unwrap();
        assert_eq!(replay(case), expected, "fixture {}", i + 1);
    }
}
