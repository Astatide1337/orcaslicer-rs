use orca_geometry::{ExPolygon, Point, Polygon, Scale};
use orca_sla::Display;
use std::io::{self, Write};

fn replay(input: &str, mut output: impl Write) {
    for line in input.lines() {
        let mut tokens = line.split_whitespace();
        macro_rules! read {
            () => {
                tokens.next().unwrap().parse().unwrap()
            };
        }
        let display = Display {
            pixels: [read!(), read!()],
            mm: [read!(), read!()],
            gamma: read!(),
            portrait: tokens.next().unwrap() == "1",
            mirror: [tokens.next().unwrap() == "1", tokens.next().unwrap() == "1"],
        };
        let mut raster = display.raster(Scale::Standard).unwrap();
        let count: usize = read!();
        for _ in 0..count {
            let holes: usize = read!();
            let mut ring = || {
                let n: usize = read!();
                Polygon { points: (0..n).map(|_| Point::new(read!(), read!())).collect() }
            };
            raster.draw(&ExPolygon { contour: ring(), holes: (0..holes).map(|_| ring()).collect() }).unwrap();
        }
        assert!(tokens.next().is_none());
        let [w, h] = raster.resolution();
        write!(output, "P5 {w} {h} 255 ").unwrap();
        output.write_all(raster.pixels()).unwrap();
        output.write_all(&raster.to_png()).unwrap();
    }
}
fn main() {
    if let Some(path) = std::env::args().nth(1) {
        return sections(&path);
    }
    replay(&io::read_to_string(io::stdin()).unwrap(), io::stdout().lock());
}
#[test]
fn cpp_layers() {
    let mut bytes = Vec::new();
    replay(include_str!("../tests/layers.txt"), &mut bytes);
    assert_eq!(bytes, include_bytes!("../tests/layers.bin").as_slice());
}

// Feed real sections to both rasterizers. This compares the raster stage
// independently of any differences in mesh slicing.
fn sections(path: &str) {
    let mut mesh = orca_mesh::TriangleMesh::read_stl_file(path, true).unwrap();
    let min = mesh.stats().min;
    let size = mesh.stats().size;
    mesh.translate(min.map(|x| -x));
    let heights = [0.1, 0.33, 0.75].map(|t| t * size[2] as f64);
    for layer in mesh.slice(&heights) {
        assert!(!layer.is_empty());
        print!("640 480 {} {} 1.8 0 1 0 {}", size[0] + 1., size[1] + 1., layer.len());
        for poly in layer {
            print!(" {}", poly.holes.len());
            for ring in std::iter::once(poly.contour).chain(poly.holes) {
                print!(" {}", ring.points.len());
                for p in ring.points {
                    print!(" {} {}", p.x, p.y);
                }
            }
        }
        println!();
    }
}
