use orca_edit::measure::*;
use std::fmt::Write;
fn replay(line: &str) -> String {
    let mut it = line.split_whitespace().map(|s| s.parse::<f64>().unwrap());
    let centers = it.next().unwrap() != 0.;
    let [a, b] = [(); 2].map(|_| {
        let t = it.next().unwrap() as u8;
        let [p, q] = [(); 2].map(|_| std::array::from_fn(|_| it.next().unwrap()));
        let r = it.next().unwrap();
        match t {
            1 => Feature::Point(p),
            2 => Feature::Edge([p, q]),
            4 => Feature::Circle { center: p, normal: q, radius: r },
            8 => Feature::Plane { normal: p, origin: q, edges: &[] },
            _ => panic!(),
        }
    });
    let m = measure(a, b, centers).unwrap();
    let s = assembly(a, b);
    let mut out: String = [
        m.can_set_xyz,
        s.set_parallel,
        s.coincide,
        s.reverse_first,
        s.reverse_second,
        s.around_center,
        s.parallel_distance.is_some(),
    ]
    .map(|x| if x { '1' } else { '0' })
    .into_iter()
    .collect();
    fn emit(out: &mut String, v: impl IntoIterator<Item = f64>) {
        for n in v {
            write!(out, " {:x}", n.to_bits()).unwrap()
        }
    }
    emit(&mut out, [s.angle as f64]);
    if let Some(d) = s.parallel_distance {
        emit(&mut out, [d as f64])
    }
    for d in [m.strict, m.infinite] {
        if let Some(d) = d {
            out.push_str(" 1");
            emit(&mut out, [d.length]);
            emit(&mut out, d.from);
            emit(&mut out, d.to)
        } else {
            out.push_str(" 0")
        }
    }
    if let Some(v) = m.xyz {
        out.push_str(" xyz");
        emit(&mut out, v)
    }
    if let Some(g) = m.angle {
        write!(out, " angle {}", u8::from(g.coplanar)).unwrap();
        emit(&mut out, [g.radians]);
        emit(&mut out, g.center);
        emit(&mut out, g.edges.into_iter().flatten().flatten());
        emit(&mut out, [g.radius])
    }
    out
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()))
    }
}
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference_measures() {
    let input = include_str!("../../../oracle/edit/measure.txt");
    let expected = include_str!("../../../oracle/edit/measure_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
