use orca_arachne::Strategy;
use orca_geometry::Scale;
use std::fmt::Write;

fn answer(row: &str) -> String {
    let mut input = row.split_whitespace();
    macro_rules! read {
        () => {
            input.next().unwrap().parse().unwrap()
        };
    }
    let s = Strategy {
        scale: Scale::Standard,
        outer: read!(),
        inner: read!(),
        transition_length: read!(),
        angle: read!(),
        thin_walls: input.next() == Some("1"),
        min_bead: read!(),
        min_feature: read!(),
        split: read!(),
        add: read!(),
        limit: read!(),
        offset: read!(),
        radius: read!(),
        min_ratio: read!(),
    };
    let t = read!();
    let lower = read!();
    let count: i64 = read!();
    let n = s.optimal_count(t);
    let b = s.compute(t, if count < 0 { n } else { count });
    let mut out = format!(
        "{n} {} {} {} {} {} {}",
        s.optimal_thickness(lower),
        s.transition_thickness(lower),
        s.transitioning_length(lower),
        s.anchor(lower).to_bits(),
        b.total_thickness,
        b.left_over
    );
    for (w, x) in b.widths.iter().zip(b.locations) {
        write!(out, " {w} {x}").unwrap()
    }
    out
}
fn main() {
    let mut out = String::new();
    for row in std::io::stdin().lines() {
        writeln!(out, "{}", answer(&row.unwrap())).unwrap()
    }
    print!("{out}")
}
#[test]
fn matches_reference() {
    let cases = include_str!("../tests/beading_requests.txt");
    let expected = include_str!("../tests/beading_answers.txt");
    assert_eq!(cases.lines().count(), expected.lines().count());
    for (case, result) in cases.lines().zip(expected.lines()) {
        assert_eq!(answer(case), result, "{case}")
    }
}
