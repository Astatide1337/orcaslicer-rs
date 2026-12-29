use orca_edit::{PaintChannel, PaintStroke, PaintTool, paint};
use orca_model::{ModelObject, ModelVolumeType};
fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [x, y, z, r, angle, tool, facet, state, split, partial] =
        std::array::from_fn(|_| fields.next().unwrap().parse::<f32>().unwrap());
    let path = fields.next().unwrap();
    let mesh = if matches!(path, "-" | "@") {
        orca_mesh::its_make_cube(x as f64, y as f64, z as f64)
    } else {
        let Ok(m) = orca_mesh::TriangleMesh::read_stl_file(path, true) else { return "load-error".into() };
        m.its().clone()
    };
    let mut transform = orca_geometry::Transformation::default();
    let mut channel = PaintChannel::Colour;
    let mut clip = None;
    let mut highlight_degrees = 0.;
    if path == "@" {
        let [ch, x, y, z, d, h] = std::array::from_fn(|_| fields.next().unwrap().parse::<f32>().unwrap());
        channel =
            [PaintChannel::Colour, PaintChannel::Support, PaintChannel::Seam, PaintChannel::FuzzySkin][ch as usize];
        transform =
            orca_geometry::Transformation::from_linear([[x.into(), 0., 0.], [0., y.into(), 0.], [0., 0., z.into()]]);
        clip = Some([0., 0., 1., d]);
        highlight_degrees = h;
    }
    let mut obj = ModelObject::default();
    let v = obj.add_shared_volume(mesh.into(), ModelVolumeType::ModelPart);
    let facet = facet as usize;
    let [a, b, c] = v.mesh.triangle(facet);
    let hit: [f32; 3] = std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.);
    let eye = std::array::from_fn(|i| hit[i] + [2., 3., 5.][i]);
    if (3.0..7.0).contains(&tool) {
        v.mmu_segmentation_facets.set_triangle_from_string(0, "4");
    }
    let prepaint = (5.0..7.0).contains(&tool);
    let tool = match tool as usize {
        0 => PaintTool::Sphere(r),
        1 => PaintTool::Circle(r),
        2 => PaintTool::HeightRange { z: hit[2], height: r },
        3 => PaintTool::SmartFill(angle),
        5 => PaintTool::GapFill(r),
        7 => PaintTool::Capsule3D { radius: r, end: b },
        8 => PaintTool::Capsule2D { radius: r, end: b },
        _ => PaintTool::Bucket { angle, propagate: split != 0. },
    };
    let stroke = PaintStroke {
        tool,
        facet,
        hit,
        eye,
        transform,
        clip,
        state: state as u8,
        split: split != 0.,
        partial: partial != 0.,
        highlight_degrees,
        up: [0., 0., 1.],
    };
    if prepaint {
        paint(
            v,
            PaintChannel::Colour,
            PaintStroke { tool: PaintTool::Sphere(r), state: 2, split: true, partial: false, ..stroke },
            |_, _| true,
        )
        .unwrap();
    }
    paint(v, channel, stroke, |_, _| true).unwrap();
    let paint = match channel {
        PaintChannel::Colour => &v.mmu_segmentation_facets,
        PaintChannel::Support => &v.supported_facets,
        PaintChannel::Seam => &v.seam_facets,
        PaintChannel::FuzzySkin => &v.fuzzy_skin_facets,
    };
    let mut output = String::new();
    for i in 0..v.mesh.indices().len() {
        output.push_str(&paint.get_triangle_as_string(i));
        output.push('/');
    }
    output
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference_brushes() {
    let input = include_str!("../../../oracle/edit/brush.txt");
    let expected = include_str!("../../../oracle/edit/brush_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
