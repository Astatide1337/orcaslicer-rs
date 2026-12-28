use orca_geometry::*;
use orca_mesh::IndexedTriangleSet;
use orca_slicer::print::{Layer, LayerRegion, PrintRegion, contour_z::ContourMesh};
use orca_toolpath::*;
use std::fmt::Write;
fn run(input: &str) -> String {
    use ExtrusionRole::*;
    let mut out = String::new();
    let mut region = PrintRegion { config: Default::default(), gradient_volume: Option::None };
    for line in input.lines() {
        let mut it = line.split_whitespace().map(|x| x.parse::<i64>().unwrap());
        let mut next = || it.next().unwrap();
        let h = next() as f64;
        region.config.zaa_min_z = next() as f64 / 1000.;
        region.config.zaa_minimize_perimeter_height = next() as f64;
        let role = [ExternalPerimeter, Perimeter, TopSolidInfill, Ironing, InternalInfill][next() as usize];
        region.config.zaa_enabled = next() != 0;
        let perimeter = next() != 0;
        let n = next();
        let vertices =
            [[-4., -4.], [4., -4.], [4., 4.], [-4., 4.], [0., 0.]].map(|[x, y]| [x, y, next() as f32 / 1000000.]);
        let mesh = IndexedTriangleSet::new(vertices.to_vec(), (0..4).map(|i| [i, (i + 1) % 4, 4]).collect()).unwrap();
        let surface = ContourMesh::new(&mesh, -(mesh.bounds().0[2] as f64));
        let mut layer = Layer {
            id: 1,
            height: h / 1000.,
            print_z: 1.,
            slice_z: 1. - h / 2000.,
            regions: vec![LayerRegion::default()],
            ..Layer::default()
        };
        fn collection(r: &mut LayerRegion, perimeter: bool) -> &mut ExtrusionEntityCollection {
            if perimeter { &mut r.perimeters } else { &mut r.fills }
        }
        let p = Polyline3::new((0..n).map(|_| Point3::new(next(), next(), next())).collect());
        collection(&mut layer.regions[0], perimeter).entities.push(ExtrusionEntity::Path(ExtrusionPath::new(
            p,
            role,
            0.1,
            0.45,
            h as f32 / 1000.,
        )));
        layer.make_contour_z(&surface, std::slice::from_ref(&region), Scale::Standard);
        let path = &collection(&mut layer.regions[0], perimeter).entities[0].paths()[0];
        write!(out, "{} {} {}", path.z_contoured as u8, path.polyline.points.len(), path.polyline.fitting_result.len())
            .unwrap();
        for q in &path.polyline.points {
            write!(out, " {} {} {}", q.x, q.y, q.z).unwrap()
        }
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

#[test]
fn object_steps() {
    use orca_config::{DynamicConfig, SubstitutionContext, SubstitutionRule};
    use orca_model::{Model, ModelVolumeType};
    use orca_slicer::print::Print;
    let mut model = Model::default();
    let o = model.add_object();
    o.add_volume(orca_mesh::its_make_cube(10., 10., 1.), ModelVolumeType::ModelPart);
    o.add_instance(Transformation::default());
    let mut config = DynamicConfig::full_print_config();
    let mut ctx = SubstitutionContext::new(SubstitutionRule::Disable);
    for (key, value) in [
        ("zaa_enabled", "1"),
        ("zaa_min_z", "0.08"),
        ("enable_overhang_speed", "1"),
        ("slowdown_for_curled_perimeters", "1"),
        ("outer_wall_line_width", "0.45"),
    ] {
        config.set_deserialize(key, value, &mut ctx).unwrap();
    }
    let mut print = Print::default();
    print.apply(model, config).unwrap();
    let object = &mut print.objects[0];
    assert!(object.need_z_contouring());
    for (id, radius) in [1000000, 1360000].into_iter().enumerate() {
        let mut r = LayerRegion::default();
        let p = Polyline3::new(vec![
            Point3::new(-radius, -radius, 0),
            Point3::new(radius, -radius, 0),
            Point3::new(radius, radius, 0),
            Point3::new(-radius, radius, 0),
            Point3::new(-radius, -radius, 0),
        ]);
        let path = ExtrusionPath::new(p, ExtrusionRole::ExternalPerimeter, 0.1, 0.45, 0.2);
        r.perimeters.entities.push(ExtrusionEntity::Loop(ExtrusionLoop { paths: vec![path], ..Default::default() }));
        object.layers.push(Layer {
            id,
            height: 0.2,
            print_z: 1.05,
            slice_z: 0.95,
            regions: vec![r],
            ..Default::default()
        });
    }
    print.estimate_curled_extrusions().unwrap();
    let object = &mut print.objects[0];
    assert!(!object.layers[1].curled_lines.is_empty());
    object.estimate_curled_extrusions(&print.settings, false).unwrap();
    assert!(object.layers[1].curled_lines.is_empty());
    object.contour_z(print.settings.scale);
    for l in &object.layers {
        let path = &l.regions[0].perimeters.entities[0].paths()[0];
        assert_eq!(path.z_contoured, l.id == 1);
        assert!(path.polyline.points.iter().all(|p| p.z == if l.id == 1 { -50000 } else { 0 }));
    }
}
