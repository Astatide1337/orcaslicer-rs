use std::io::Read;
fn main() {
    if std::env::args().len() == 3 {
        return pictures();
    }
    let mut pixels = vec![];
    std::io::stdin().read_to_end(&mut pixels).unwrap();
    let spec = std::env::args().nth(1).unwrap();
    print!(
        "{}",
        orca_project::thumbnails::blocks(&spec, |width, height| orca_project::Picture {
            width,
            height,
            pixels: pixels.clone()
        })
        .unwrap()
    );
}

// Compare single-plate reference projects, including the actual encoded pick IDs.
fn pictures() {
    use orca_project::{
        LoadStrategy as Load, Picture, read_archive,
        thumbnails::{PICTURES, Scene, View},
    };
    use std::path::PathBuf;
    let input = PathBuf::from(std::env::args().nth(1).unwrap());
    let output = PathBuf::from(std::env::args().nth(2).unwrap());
    std::fs::create_dir_all(&output).unwrap();
    let p = read_archive(&input, Load::LOAD_MODEL | Load::LOAD_CONFIG | Load::ADD_DEFAULT_INSTANCES).unwrap();
    assert_eq!(p.plates.len(), 1);
    let mut scene = Scene::default();
    for obj in &p.model.objects {
        for i in 0..obj.instances.len() {
            scene.add(obj, i, &p.config, true);
        }
    }
    let orca_config::Value::Points(points) = &p.config.get("printable_area").unwrap().value else { panic!() };
    let mut bed = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for p in points {
        for (i, &v) in p.iter().enumerate() {
            bed[0][i] = bed[0][i].min(v);
            bed[1][i] = bed[1][i].max(v);
        }
    }
    for v in &mut bed[0][..2] {
        *v -= orca_geometry::EPSILON;
    }
    for v in &mut bed[1][..2] {
        *v += orca_geometry::EPSILON;
    }
    bed[0][2] = 0.;
    bed[1][2] = p.config.float("printable_height").unwrap();
    for ((_, prefix), view) in PICTURES.into_iter().zip([View::Plate, View::NoLight, View::Top, View::Pick]) {
        let Some(original) = p.parts.get(&format!("Metadata/{prefix}_1.png")) else { continue };
        let old = Picture::from_png(original).unwrap();
        let pic = scene.render(old.width, old.height, view, bed);
        let mut different = 0;
        let mut union = 0;
        let mut both = 0;
        for (a, b) in old.pixels.chunks_exact(4).zip(pic.pixels.chunks_exact(4)) {
            different += usize::from(a != b);
            union += usize::from(a[3] != 0 || b[3] != 0);
            both += usize::from(a[3] != 0 && b[3] != 0);
        }
        println!("{} {prefix} {different} differing pixels, occupied intersection {both}/{union}", input.display());
        std::fs::write(output.join(format!("{prefix}-original.png")), original).unwrap();
        std::fs::write(output.join(format!("{prefix}-rust.png")), pic.to_png()).unwrap();
    }
}
