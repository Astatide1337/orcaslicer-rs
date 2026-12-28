use orca_regex::{Captures, Error, Regex};
use std::{
    fmt::Write,
    io::{self, BufRead, Write as _},
};
fn unhex(s: &str) -> Vec<u8> {
    s.as_bytes().chunks_exact(2).map(|b| u8::from_str_radix(std::str::from_utf8(b).unwrap(), 16).unwrap()).collect()
}
fn hex(out: &mut String, s: &[u8]) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    out.reserve(2 * s.len());
    for &b in s {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
}
fn print(out: &mut String, m: Captures<'_>) {
    out.push('[');
    for r in m.ranges {
        if let Some(r) = r { write!(out, "{},{};", r.start, r.end).unwrap() } else { out.push_str("-;") }
    }
    out.push(']')
}
fn run(out: &mut String, r: Regex, s: &[u8], f: &[u8]) -> Result<(), Error> {
    if let Some(m) = r.full_match(s)? {
        print(out, m)
    }
    out.push('|');
    if let Some(m) = r.search(s)? {
        print(out, m)
    }
    out.push('|');
    for m in r.iter(s) {
        print(out, m?)
    }
    out.push('|');
    hex(out, &r.replace_all(s, f)?);
    Ok(())
}
fn main() {
    if std::env::args().len() > 1 {
        let r = Regex::new(b".*PRINTER_MODEL_MK4IS.*").unwrap();
        let start = std::time::Instant::now();
        let mut n = 0;
        for _ in 0..1000000 {
            n += usize::from(
                r.is_match(std::hint::black_box(b"  PRINTER_VENDOR_PRUSA3D  PRINTER_MODEL_MK4IS  ")).unwrap(),
            )
        }
        println!("{n} {}", start.elapsed().as_secs_f64());
        return;
    }
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        writeln!(stdout, "{}", replay(&line)).unwrap()
    }
}
fn replay(line: &str) -> String {
    let mut parts = line.split_whitespace().map(unhex);
    let p = parts.next().unwrap();
    let s = parts.next().unwrap();
    let f = parts.next().unwrap();
    let mut out = String::new();
    match Regex::new(&p) {
        Ok(r) => {
            if let Err(e) = run(&mut out, r, &s, &f) {
                write!(out, "E{},{} ", e.code, e.position).unwrap();
                hex(&mut out, &e.message)
            }
        }
        Err(e) => {
            write!(out, "E{},{} ", e.code, e.position).unwrap();
            hex(&mut out, &e.message)
        }
    }
    out
}

#[test]
fn boost_cases() {
    for (n, row) in
        include_str!("../tests/boost.txt").lines().chain(include_str!("../tests/recursion.txt").lines()).enumerate()
    {
        let (request, expected) = row.split_once('\t').unwrap();
        assert_eq!(replay(request), expected, "line {}: {request}", n + 1);
    }
}
