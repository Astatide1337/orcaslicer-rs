use orca_edit::texture::Adjustments;
use std::fmt::Write;

fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [width, height, channels] = std::array::from_fn(|_| fields.next().unwrap().parse::<usize>().unwrap());
    let mut seed = fields.next().unwrap().parse::<u32>().unwrap();
    let [brightness, contrast, sharpness, blur, hue_deg] =
        std::array::from_fn(|_| fields.next().unwrap().parse().unwrap());
    let adjustment = Adjustments { brightness, contrast, sharpness, blur, hue_deg };
    let mut generate = |n| {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                (seed >> 24) as u8
            })
            .collect::<Vec<_>>()
    };
    let mut pixels = generate(width * height);
    let mut rgb = generate(if channels == 3 { width * height * 3 } else { 0 });
    adjustment.apply(width, height, &mut pixels, &mut rgb).unwrap();
    let mut out = String::new();
    for v in pixels.into_iter().chain(rgb) {
        write!(out, "{v:02x}").unwrap();
    }
    out
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference_adjustments() {
    let input = include_str!("../../../oracle/edit/adjust.txt");
    let expected = include_str!("../../../oracle/edit/adjust_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
