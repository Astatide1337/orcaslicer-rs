use orca_geometry::{ExPolygon, Point, Polygon, Scale};
use orca_sla::{Exposure, Layer};
use std::{
    fmt::Write,
    io::{self, BufRead},
};

fn merge(line: &str) -> (Vec<Vec<ExPolygon>>, orca_sla::Statistics) {
    let mut tokens = line.split_whitespace();
    macro_rules! read {
        () => {
            tokens.next().unwrap().parse().unwrap()
        };
    }
    let settings = Exposure {
        display_mm: [read!(), read!()],
        area_fill_percent: read!(),
        fast_tilt: read!(),
        slow_tilt: read!(),
        initial: read!(),
        normal: read!(),
        faded_layers: read!(),
    };
    let count: usize = read!();
    let layers = (0..count).map(|_| {
        let height_mm = read!();
        let mut polygons = || {
            let n: usize = read!();
            (0..n)
                .map(|_| {
                    let holes: usize = read!();
                    let mut ring = || {
                        let n: usize = read!();
                        Polygon { points: (0..n).map(|_| Point::new(read!(), read!())).collect() }
                    };
                    ExPolygon { contour: ring(), holes: (0..holes).map(|_| ring()).collect() }
                })
                .collect()
        };
        Layer { height_mm, models: polygons(), supports: polygons() }
    });
    let (slices, stats) = settings.merge(layers, Scale::Standard);
    assert!(tokens.next().is_none());
    (slices, stats)
}
fn replay(line: &str) -> String {
    let (slices, stats) = merge(line);
    let mut out = String::new();
    for layer in slices {
        write!(out, " {}", layer.len()).unwrap();
        for p in layer {
            write!(out, " {}", p.holes.len()).unwrap();
            for r in std::iter::once(p.contour).chain(p.holes) {
                write!(out, " {}", r.points.len()).unwrap();
                for pt in r.points {
                    write!(out, " {} {}", pt.x, pt.y).unwrap();
                }
            }
        }
    }
    write!(out, " {} {}", stats.fast_layers, stats.slow_layers).unwrap();
    for value in [stats.estimated_seconds, stats.object_mm3, stats.support_mm3].into_iter().chain(stats.layer_seconds) {
        write!(out, " {:x}", value.to_bits()).unwrap();
    }
    out
}
fn archive(line: &str, original: &[u8], timestamp: &str) -> Vec<u8> {
    let (layers, statistics) = merge(line);
    let imported = orca_sla::archive::read(original).unwrap();
    assert_eq!(imported.images.len(), layers.len());
    let job = orca_sla::archive::Job {
        project: "Resin",
        profile: &imported.profile,
        statistics: &statistics,
        hollow: false,
        timestamp_utc: timestamp,
        build_id: "",
    };
    let bytes = job.write(&layers, Scale::Standard).unwrap();
    assert_eq!(orca_sla::archive::read(&bytes).unwrap().images, imported.images);
    bytes
}
fn mesh_dump(bytes: &[u8]) -> String {
    let archive = orca_sla::archive::read(bytes).unwrap();
    let mesh = archive.mesh([2, 2], Scale::Standard).unwrap();
    let mut out = String::new();
    for v in mesh.vertices() {
        writeln!(out, "{:x} {:x} {:x}", v[0].to_bits(), v[1].to_bits(), v[2].to_bits()).unwrap();
    }
    for t in mesh.indices() {
        writeln!(out, "{} {} {}", t[0], t[1], t[2]).unwrap();
    }
    out
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    if args.len() == 4 {
        let input = io::read_to_string(io::stdin()).unwrap();
        let bytes = archive(&input, &std::fs::read(&args[1]).unwrap(), &args[2]);
        print!("{}", mesh_dump(&std::fs::read(&args[1]).unwrap()));
        std::fs::write(&args[3], bytes).unwrap();
        return;
    }
    for line in io::stdin().lock().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference_jobs() {
    let output = include_str!("../tests/jobs.txt").lines().map(replay).collect::<Vec<_>>().join("\n");
    assert_eq!(output + "\n", include_str!("../tests/stats.txt"));
}

#[test]
fn reference_archive() {
    use std::io::{Cursor, Read};
    use zip::ZipArchive;
    let original = include_bytes!("../tests/original.sl1");
    assert_eq!(mesh_dump(original), include_str!("../tests/mesh.txt"));
    let mut source = ZipArchive::new(Cursor::new(original)).unwrap();
    let mut config = String::new();
    source.by_name("config.ini").unwrap().read_to_string(&mut config).unwrap();
    let timestamp = config.lines().find_map(|line| line.strip_prefix("fileCreationTimestamp = ")).unwrap();
    let bytes = archive(include_str!("../tests/original.txt"), original, timestamp);
    let mut output = ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert_eq!(source.len(), output.len());
    for i in 0..source.len() {
        let mut a = source.by_index(i).unwrap();
        let mut b = output.by_index(i).unwrap();
        assert_eq!(a.name().unwrap(), b.name().unwrap());
        let mut expected = Vec::new();
        let mut actual = Vec::new();
        a.read_to_end(&mut expected).unwrap();
        b.read_to_end(&mut actual).unwrap();
        assert_eq!(expected, actual);
    }
}
