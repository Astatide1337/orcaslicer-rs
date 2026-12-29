fn replay(input: &str) -> String {
    let mut it = input.split_whitespace().map(|s| s.parse::<u8>().unwrap());
    let count = it.next().unwrap();
    let colors: Vec<_> =
        (0..count).map(|_| (std::array::from_fn(|_| it.next().unwrap()), it.next().unwrap() != 0)).collect();
    let mut f = orca_edit::texture::quantizer(&colors);
    (0..24 * 24 * 24)
        .map(|i| {
            let rgb = [i / 576, (i / 24) % 24, i % 24].map(|v| (v as f32 + 0.5) / 24.);
            char::from(b'A' + f(rgb).unwrap())
        })
        .collect()
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference_palette() {
    let cases = include_str!("../../../oracle/edit/palette.txt");
    let expected = include_str!("../../../oracle/edit/palette_expected.txt");
    assert_eq!(cases.lines().count(), expected.lines().count());
    for (line, answer) in cases.lines().zip(expected.lines()) {
        for (i, (actual, expected)) in replay(line).bytes().zip(answer.bytes()).enumerate() {
            assert_eq!(actual, expected, "cell {i}")
        }
        assert_eq!(answer.len(), 24 * 24 * 24);
    }
}
