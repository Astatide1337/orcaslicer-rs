use orca_clipper2::*;
use std::fmt::Write;
#[cfg(not(test))]
use std::io::{self, BufRead, Write as IoWrite};
fn read(it: &mut std::str::SplitWhitespace) -> Paths64 {
    fn num(it: &mut std::str::SplitWhitespace) -> i64 {
        it.next().unwrap().parse().unwrap()
    }
    (0..num(it))
        .map(|_| {
            (0..num(it))
                .map(|_| Point64::new(num(it), num(it)))
                .collect()
        })
        .collect()
}
fn path(w: &mut String, v: &Path64) {
    write!(w, " {}", v.len()).unwrap();
    for p in v {
        write!(w, " {} {}", p.x, p.y).unwrap();
    }
}
fn paths(w: &mut String, p: &Paths64) {
    write!(w, " {}", p.len()).unwrap();
    for v in p {
        path(w, v)
    }
}
fn tree(w: &mut String, t: &PolyTree64, i: usize) {
    write!(w, " {}", t.nodes[i].count()).unwrap();
    for &j in t.nodes[i].children() {
        path(w, t.nodes[j].polygon());
        tree(w, t, j)
    }
}
fn paths_d(w: &mut String, result: PathsD) {
    write!(w, " {}", result.len()).unwrap();
    for v in result {
        write!(w, " {}", v.len()).unwrap();
        for p in v {
            write!(w, " {:x} {:x}", p.x.to_bits(), p.y.to_bits()).unwrap();
        }
    }
}
fn doubles(p: &Paths64) -> PathsD {
    p.iter()
        .map(|v| {
            v.iter()
                .map(|q| PointD::new(q.x as f64 / 10., q.y as f64 / 10.))
                .collect()
        })
        .collect()
}
fn paths_z(w: &mut String, v: z::Paths64) {
    write!(w, " {}", v.len()).unwrap();
    for p in v {
        write!(w, " {}", p.len()).unwrap();
        for q in p {
            write!(w, " {} {} {}", q.x, q.y, q.z).unwrap();
        }
    }
}
fn zs(p: &Paths64) -> z::Paths64 {
    p.iter()
        .map(|v| {
            v.iter()
                .enumerate()
                .map(|(i, q)| z::Point64::new_z(q.x, q.y, i as i64 + 1))
                .collect()
        })
        .collect()
}
pub fn replay(line: &str) -> String {
    let mut it = line.split_whitespace();
    let [op, a, b, f] = std::array::from_fn(|_| it.next().unwrap().parse::<usize>().unwrap());
    let d = it.next().unwrap().parse::<f64>().unwrap();
    let (s, c, o) = (read(&mut it), read(&mut it), read(&mut it));
    let mut w = op.to_string();
    let ct = [
        ClipType::NoClip,
        ClipType::Intersection,
        ClipType::Union,
        ClipType::Difference,
        ClipType::Xor,
    ][a];
    let fr = [
        FillRule::EvenOdd,
        FillRule::NonZero,
        FillRule::Positive,
        FillRule::Negative,
    ][b % 4];
    let (mut r, mut l) = (vec![], vec![]);
    let rect = Rect64::new(-5, -5, 5, 5);
    let flag = f & 1 != 0;
    match op {
        0 | 1 => {
            let mut cl = Clipper64::new();
            cl.set_preserve_collinear(flag);
            cl.set_reverse_solution(f & 2 != 0);
            cl.add_subject(&s);
            cl.add_clip(&c);
            cl.add_open_subject(&o);
            if op == 1 {
                let mut t = PolyTree64::new();
                write!(w, " {}", cl.execute_tree(ct, fr, &mut t, &mut l) as u8).unwrap();
                tree(&mut w, &t, 0)
            } else {
                write!(w, " {}", cl.execute(ct, fr, &mut r, Some(&mut l)) as u8).unwrap();
                paths(&mut w, &r)
            }
            paths(&mut w, &l)
        }
        2 => {
            let mut co =
                ClipperOffset::new(2., if f & 4 != 0 { 0.25 } else { 0. }, flag, f & 2 != 0);
            co.add_paths(
                &s,
                [
                    JoinType::Square,
                    JoinType::Bevel,
                    JoinType::Round,
                    JoinType::Miter,
                ][a],
                [
                    EndType::Polygon,
                    EndType::Joined,
                    EndType::Butt,
                    EndType::Square,
                    EndType::Round,
                ][b],
            );
            if f & 8 != 0 {
                co.execute_with_callback(
                    Box::new(move |_, _, i, j| d + ((i + j) % 3) as f64),
                    &mut r,
                )
            } else {
                co.execute(d, &mut r)
            }
            paths(&mut w, &r)
        }
        3 => paths(&mut w, &rect_clip_64(&rect, &s)),
        4 => paths(&mut w, &rect_clip_lines_64(&rect, &s)),
        5 => {
            write!(w, " {}", triangulate_64(&s, &mut r, flag) as i32).unwrap();
            paths(&mut w, &r)
        }
        6 => paths(
            &mut w,
            &if a != 0 {
                minkowski_sum(&c[0], &s[0], flag)
            } else {
                minkowski_diff(&c[0], &s[0], flag)
            },
        ),
        7 => {
            paths(&mut w, &simplify_paths(&s, d, flag));
            paths(&mut w, &ramer_douglas_peucker_paths(&s, d));
            for v in &s {
                path(&mut w, &trim_collinear_64(v, flag))
            }
        }
        8 => {
            let mut cl = ClipperD::new(2);
            cl.add_subject(&doubles(&s));
            cl.add_clip(&doubles(&c));
            let mut result = vec![];
            cl.execute(ct, fr, &mut result, None);
            paths_d(&mut w, result);
        }
        9 => {
            use orca_clipper2::z::{ClipType as Ct, FillRule as Fr};
            let mut cl = z::Clipper64::new();
            cl.set_preserve_collinear(flag);
            cl.set_reverse_solution(f & 2 != 0);
            cl.set_z_callback(|a, b, c, d, p| p.z = a.z + 11 * b.z + 121 * c.z + 1331 * d.z);
            cl.add_subject(&zs(&s));
            cl.add_clip(&zs(&c));
            cl.add_open_subject(&zs(&o));
            let (mut r, mut l) = (vec![], vec![]);
            write!(
                w,
                " {}",
                cl.execute(
                    [
                        Ct::NoClip,
                        Ct::Intersection,
                        Ct::Union,
                        Ct::Difference,
                        Ct::Xor
                    ][a],
                    [Fr::EvenOdd, Fr::NonZero, Fr::Positive, Fr::Negative][b],
                    &mut r,
                    Some(&mut l)
                ) as u8
            )
            .unwrap();
            paths_z(&mut w, r);
            paths_z(&mut w, l);
        }
        10 => {
            let mut emit = |v: f64| write!(w, " {:x}", v.to_bits()).unwrap();
            emit(area_paths(&s));
            emit(area_paths(&doubles(&s)));
            for v in &s {
                emit(area(v));
                if v.len() >= 3 {
                    emit(distance_sqr(v[0], v[1]));
                    emit(perpendic_dist_from_line_sqrd(v[0], v[1], v[2]));
                    emit(cross_product_three_points(v[0], v[1], v[2]));
                    emit(dot_product_three_points(v[0], v[1], v[2]));
                }
            }
        }
        11 => {
            let mut p = s[0].clone();
            let cmp = |x: &Point64, y: &Point64| x.x.cmp(&y.x);
            libstdcxx_sort::sort_by(&mut p, cmp);
            path(&mut w, &p);
            p.clone_from(&s[0]);
            let n = p.len();
            libstdcxx_sort::make_heap_by(&mut p[..n - 1], cmp);
            libstdcxx_sort::push_heap_by(&mut p, cmp);
            path(&mut w, &p);
            for i in (2..=n).rev() {
                libstdcxx_sort::pop_heap_by(&mut p[..i], cmp)
            }
            path(&mut w, &p);
        }
        12 => {
            let v = doubles(&s);
            let pattern = doubles(&c);
            let bounds = RectD::new(-0.5, -0.5, 0.5, 0.5);
            paths_d(&mut w, rect_clip_d(&bounds, &v, 2));
            paths_d(&mut w, rect_clip_lines_d(&bounds, &v, 2));
            let join = [
                JoinType::Square,
                JoinType::Bevel,
                JoinType::Round,
                JoinType::Miter,
            ][a];
            let end = [
                EndType::Polygon,
                EndType::Joined,
                EndType::Butt,
                EndType::Square,
                EndType::Round,
            ][b];
            paths_d(&mut w, inflate_paths_d(&v, d / 10., join, end, 2., 2, 0.01));
            paths_d(&mut w, minkowski_sum_d(&pattern[0], &v[0], flag, 2));
            let mut triangles = vec![];
            write!(
                w,
                " {}",
                triangulate_d(&pattern, 2, &mut triangles, flag) as i32
            )
            .unwrap();
            paths_d(&mut w, triangles);
        }
        13 => {
            use orca_clipper2::z::{EndType as E, JoinType as J};
            let mut co = z::ClipperOffset::new(2., 0., flag, f & 2 != 0);
            co.add_paths(
                &zs(&s),
                [J::Square, J::Bevel, J::Round, J::Miter][a],
                [E::Polygon, E::Joined, E::Butt, E::Square, E::Round][b],
            );
            let mut result = vec![];
            co.execute(d, &mut result);
            paths_z(&mut w, result);
        }
        _ => unreachable!(),
    }
    w
}
#[cfg(not(test))]
fn main() {
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        writeln!(out, "{}", replay(&line.unwrap())).unwrap()
    }
}
