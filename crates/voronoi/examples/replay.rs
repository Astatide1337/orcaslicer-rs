use orca_voronoi::{Diagram, EdgeId, VertexId, construct_voronoi};
use std::fmt::Write as _;
#[cfg(not(test))]
use std::io::{self, BufRead, Write};
fn dump(d: &Diagram) -> String {
    let e = |a: Option<EdgeId>| a.map_or(-1, |i| i.u32() as i64);
    let v = |a: Option<VertexId>| a.map_or(-1, |i| i.u32() as i64);
    let mut out = format!("{},{},{} ", d.num_cells(), d.num_vertices(), d.num_edges());
    for c in d.cells() {
        write!(
            out,
            "C{},{},{},{} ",
            c.source_index().u32(),
            c.source_category() as u8,
            e(c.get_incident_edge()),
            c.get_color()
        )
        .unwrap();
    }
    for a in d.vertices() {
        write!(
            out,
            "V{:x},{:x},{},{} ",
            a.x().to_bits(),
            a.y().to_bits(),
            e(a.get_incident_edge().ok()),
            a.get_color()
        )
        .unwrap();
    }
    for a in d.edges() {
        write!(
            out,
            "E{},{},{},{},{},{},{},{},{}{}{},{} ",
            a.cell().unwrap().u32(),
            v(a.vertex0()),
            v(a.vertex1(d)),
            e(a.twin().ok()),
            e(a.next().ok()),
            e(a.prev().ok()),
            e(a.rot_next(d)),
            e(a.rot_prev(d)),
            a.is_linear() as u8,
            a.is_primary() as u8,
            a.is_finite(d) as u8,
            a.get_color()
        )
        .unwrap();
    }
    out.pop();
    out
}
pub fn replay(line: &str, bench: bool) -> String {
    let mut it = line.split_whitespace().map(|x| x.parse::<i64>().unwrap());
    let n = it.next().unwrap();
    let m = it.next().unwrap();
    let mut next = || it.next().unwrap();
    let p: Vec<_> = (0..n).map(|_| std::array::from_fn(|_| next())).collect();
    let s: Vec<_> = (0..m).map(|_| std::array::from_fn(|_| next())).collect();
    let start = std::time::Instant::now();
    let d = construct_voronoi(&p, &s).unwrap();
    if bench {
        format!("{} {}", d.num_edges(), start.elapsed().as_secs_f64())
    } else {
        dump(&d)
    }
}
#[cfg(not(test))]
fn main() {
    let bench = std::env::args().len() > 1;
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        writeln!(out, "{}", replay(&line.unwrap(), bench)).unwrap();
    }
}
