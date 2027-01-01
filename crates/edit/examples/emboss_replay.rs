use orca_edit::emboss::*;
use orca_geometry::{ExPolygon, Point, Polygon, Transformation};
use std::fmt::Write;
fn polygon(out: &mut String, p: &Polygon) {
    out.push_str(" p");
    for q in &p.points {
        write!(out, " {} {}", q.x, q.y).unwrap()
    }
}
fn bits(out: &mut String, mesh: &orca_mesh::IndexedTriangleSet) {
    for v in mesh.vertices().iter().flatten() {
        write!(out, " {:x}", v.to_bits()).unwrap()
    }
    for f in mesh.indices().iter().flatten() {
        write!(out, " {f:x}").unwrap()
    }
}
fn replay(line: &str) -> String {
    let mut it = line.split_whitespace();
    let mode = it.next().unwrap();
    let mut out = mode.to_owned();
    match mode {
        "svg" => {
            let scale = it.next().unwrap().parse().unwrap();
            let tol = it.next().unwrap().parse().unwrap();
            let data = &line.as_bytes()[line.find('<').unwrap()..];
            for d in drawing::drawn(&orca_project::nanosvg::parse(data, "mm", 96.), scale, tol).unwrap() {
                write!(out, " s{} {}", d.id, u8::from(d.healed)).unwrap();
                d.shape.iter().flat_map(ExPolygon::contours).for_each(|p| polygon(&mut out, p));
            }
        }
        "text" | "align" | "font" => {
            let file = if mode == "font" { line.splitn(8, ' ').last().unwrap() } else { it.next().unwrap() };
            let font = std::fs::read(file).unwrap();
            let size = it.next().unwrap().parse().unwrap();
            let gap = it.next().unwrap().parse().unwrap();
            use orca_model::{HorizontalAlign as H, VerticalAlign as V};
            let mut props = orca_model::FontProperties { char_gap: Some(gap), ..Default::default() };
            if mode == "font" {
                let index = it.next().unwrap().parse().unwrap();
                let bold = it.next().unwrap().parse().unwrap();
                let skew = it.next().unwrap().parse().unwrap();
                props.collection_number = Some(index);
                props.boldness = (bold != 0.).then_some(bold);
                props.skew = (skew != 0.).then_some(skew);
                let scale = text_scale_at(&font, size, index).unwrap();
                write!(out, " {}", orca_config::cxx::format_g(scale, 17)).unwrap();
            }
            if mode == "align" {
                props.line_gap = Some(it.next().unwrap().parse().unwrap());
                props.align = (
                    [H::Left, H::Center, H::Right][it.next().unwrap().parse::<usize>().unwrap()],
                    [V::Top, V::Center, V::Bottom][it.next().unwrap().parse::<usize>().unwrap()],
                );
            }
            for l in
                layout_text(&font, &it.next().unwrap().replace('|', "\n").replace('~', "\t"), size, &props, |_, _| true)
                    .unwrap()
            {
                write!(out, " g{}", l.letter as u32).unwrap();
                for p in l.shape {
                    polygon(&mut out, &p.contour);
                    for h in p.holes {
                        polygon(&mut out, &h)
                    }
                }
            }
        }
        "joined" | "glyphs" => {
            use orca_model::{HorizontalAlign as H, VerticalAlign as V};
            let size = it.next().unwrap().parse().unwrap();
            let [gap, lines, x, y] = std::array::from_fn(|_| it.next().unwrap().parse::<i32>().unwrap());
            let word = it.next().unwrap().replace('|', "\n").replace('~', "\t").replace('_', " ");
            let props = orca_model::FontProperties {
                char_gap: Some(gap),
                line_gap: Some(lines),
                align: ([H::Left, H::Center, H::Right][x as usize], [V::Top, V::Center, V::Bottom][y as usize]),
                ..Default::default()
            };
            if mode == "joined" {
                let font = std::fs::read(it.next().unwrap()).unwrap();
                let (shape, healed) = heal::joined(&layout_text(&font, &word, size, &props, |_, _| true).unwrap());
                shape.iter().flat_map(ExPolygon::contours).for_each(|r| polygon(&mut out, r));
                write!(out, " {}", i32::from(healed)).unwrap();
                return out;
            }
            let kind = it.next().unwrap();
            let [a, b, c, mx, my, mz, px, py, pz, depth, offset] =
                std::array::from_fn(|_| it.next().unwrap().parse::<f64>().unwrap());
            let mut mesh = match kind {
                "0" => orca_mesh::its_make_cube(a, b, c),
                "1" => orca_mesh::its_make_sphere(a, c),
                _ => orca_mesh::its_make_cylinder(a, b, c),
            };
            mesh.translate([mx, my, mz].map(|v| v as f32));
            let place = Transformation { matrix: [[1., 0., 0., px], [0., 0., -1., py], [0., 1., 0., pz]] };
            let font = std::fs::read(it.next().unwrap()).unwrap();
            let glyphs = layout_text(&font, &word, size, &props, |_, _| true).unwrap();
            let count = word.matches('\n').count() + 1;
            let lines = path::text_lines(&font, size, &props, count, &[(&mesh, place.inverse())]).unwrap();
            let scale = text_scale(&font, size).unwrap();
            bits(&mut out, &path::flat(&glyphs, &lines, scale, depth, offset, |_, _| true).unwrap());
        }
        "model" => {
            let [x, y, z, a, b, c, s] = std::array::from_fn(|_| it.next().unwrap().parse::<f64>().unwrap());
            let front = Transformation { matrix: [[s, 0., 0., x], [0., s, 0., y], [0., 0., s, z]] };
            let count = it.next().unwrap().parse::<usize>().unwrap();
            let contour = Polygon::new(
                (0..count)
                    .map(|_| Point::new(it.next().unwrap().parse().unwrap(), it.next().unwrap().parse().unwrap()))
                    .collect(),
            );
            let mesh =
                polygons_to_model(&[ExPolygon { contour, holes: vec![] }], front, [a, b, c], |_, _| true).unwrap();
            bits(&mut out, &mesh);
        }
        _ => panic!(),
    }
    out
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[cfg(test)]
fn compare(input: &str, expected: &str) {
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
#[test]
fn reference_emboss() {
    compare(include_str!("../../../oracle/edit/emboss.txt"), include_str!("../../../oracle/edit/emboss_expected.txt"));
}
/// The original answers these alike with glibc 2.39 and 2.44, whose sines and cosines round differently.
#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference_drawings() {
    compare(
        include_str!("../../../oracle/edit/drawings.txt"),
        include_str!("../../../oracle/edit/drawings_expected.txt"),
    );
}
/// The widths below zero leave a dash pattern that never reaches its start, where the original hangs.
#[test]
fn dashes_below_zero_end() {
    let text = r#"<svg width="-100mm" height="-100mm" viewBox="0 0 100 100"><path d="M0 0h50v50z" fill="none" stroke="black" stroke-width="-5" stroke-dasharray="5 5"/></svg>"#;
    let image = orca_project::nanosvg::parse(text.as_bytes(), "mm", 96.);
    assert_eq!(orca_edit::emboss::drawing::drawn(&image, 1e5, 1e4), Err("SVG too complex"));
}
