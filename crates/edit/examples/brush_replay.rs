use orca_edit::{PaintChannel, PaintStroke, PaintTool, paint};
use orca_model::{ModelObject, ModelVolumeType};
fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let [x, y, z, r, angle, tool, facet, state, split, partial] =
        std::array::from_fn(|_| fields.next().unwrap().parse::<f32>().unwrap());
    let path = fields.next().unwrap();
    let mesh = if path == "-" {
        orca_mesh::its_make_cube(x as f64, y as f64, z as f64)
    } else {
        let Ok(m) = orca_mesh::TriangleMesh::read_stl_file(path, true) else { return "load-error".into() };
        m.its().clone()
    };
    let mut obj = ModelObject::default();
    let v = obj.add_shared_volume(mesh.into(), ModelVolumeType::ModelPart);
    let facet = facet as usize;
    let [a, b, c] = v.mesh.triangle(facet);
    let hit: [f32; 3] = std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.);
    let eye = std::array::from_fn(|i| hit[i] + [2., 3., 5.][i]);
    if tool >= 3. {
        v.mmu_segmentation_facets.set_triangle_from_string(0, "4");
    }
    let prepaint = tool >= 5.;
    let tool = match tool as usize {
        0 => PaintTool::Sphere(r),
        1 => PaintTool::Circle(r),
        2 => PaintTool::HeightRange { z: hit[2], height: r },
        3 => PaintTool::SmartFill(angle),
        5 => PaintTool::GapFill(r),
        _ => PaintTool::Bucket { angle, propagate: split != 0. },
    };
    let stroke = PaintStroke {
        tool,
        facet,
        hit,
        eye,
        transform: Default::default(),
        clip: None,
        state: state as u8,
        split: split != 0.,
        partial: partial != 0.,
        highlight_degrees: 0.,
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
    paint(v, PaintChannel::Colour, stroke, |_, _| true).unwrap();
    let mut output = String::new();
    for i in 0..v.mesh.indices().len() {
        output.push_str(&v.mmu_segmentation_facets.get_triangle_as_string(i));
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
