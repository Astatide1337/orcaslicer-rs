use orca_export::wipe_path::*;
use orca_geometry::*;
use orca_toolpath::*;
use std::fmt::Write;
fn dump(out: &mut String, p: &Polyline) {
    write!(out, " {}", p.points.len()).unwrap();
    for q in &p.points {
        write!(out, " {} {}", q.x, q.y).unwrap()
    }
    write!(out, " {}", p.fitting_result.len()).unwrap()
}
fn run(input: &str) -> String {
    let mut out = String::new();
    for line in input.lines() {
        let mut it = line.split_whitespace().map(|x| x.parse::<i64>().unwrap());
        let mut next = || it.next().unwrap();
        let (n, m, c, h, off, len, r) =
            (next(), next(), next() != 0, next() != 0, next() as f64, next() as f64, next() as f64);
        let mut pt = || Point::new(next(), next());
        let w = pt();
        let mut p = Polyline::new((0..n).map(|_| pt()).collect());
        let t = Polyline::new((0..m).map(|_| pt()).collect());
        let scale = Scale::Standard;
        let path = ExtrusionPath::new(Polyline3::from_polyline(&p, 0), ExtrusionRole::Perimeter, 0., 0., 0.);
        let d = wipe_offset_direction(c, h);
        let dest = wipe_on_loops_destination(std::slice::from_ref(&path), off, c, h, scale);
        let mut support = WipeInwardSupport::default();
        support.append(&ExtrusionEntity::Path(path));
        write!(out, "{d} {} {}", support.inner_lines.len(), dest.is_some() as u8).unwrap();
        if let Some(x) = dest {
            write!(out, " {} {}", x.x, x.y).unwrap()
        }
        if n >= 20 && len % 3. == 0. {
            p.simplify_by_fitting_arc(5000., scale)
        }
        let spec = Wipe {
            seam_start: p.points[0],
            seam_end: *p.points.last().unwrap(),
            wipe_start: w,
            direction: d,
            offset: off,
            max_length: len,
            scale,
        };
        let mut q = p.clone();
        write!(out, " {}", offset_wipe_path(&mut q, spec) as u8).unwrap();
        dump(&mut out, &q);
        let target: Vec<_> = t.lines().collect();
        let current: Vec<_> = p.lines().collect();
        let all = [target.as_slice(), &current].concat();
        let dt = Walls::new(&target);
        let score = wipe_path_support_score(&q, w, &dt, &Walls::new(&all), r, scale);
        write!(
            out,
            " {} {} {} {}",
            score.is_some() as u8,
            score.unwrap_or_default().to_bits(),
            wipe_path_stays_on_material_side(&q, w, [d as f64; 2], &dt, &Walls::new(&current), off, c, scale) as u8,
            offset_wipe_path_toward_support(&mut p, spec, &target, &target, &current, r) as u8
        )
        .unwrap();
        dump(&mut out, &p);
        out.push('\n');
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
