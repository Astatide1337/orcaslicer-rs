use orca_edit::{Cut, CutSide};
use orca_geometry::{Transformation, assemble_transform};
use orca_model::{ModelObject, ModelVolumeType};
use std::fmt::Write;

fn matrix(out: &mut String, t: Transformation) {
    for x in t.matrix.into_iter().flatten() {
        write!(out, "{:x} ", x.to_bits()).unwrap();
    }
}
fn replay(line: &str) -> String {
    let mut fields = line.split_whitespace();
    let mut number = || fields.next().unwrap().parse::<f64>().unwrap();
    let [x, y, z, h, angle, flags, grooves, depth, width, flap, taper] = std::array::from_fn(|_| number());
    let connector = number() as i32;
    let path = fields.next().unwrap();
    let flags = flags as u32;
    let mut obj = ModelObject::default();
    obj.add_instance(Transformation::default());
    let mesh = if path == "-" {
        orca_mesh::its_make_cube(x, y, z)
    } else {
        let Ok(mesh) = orca_mesh::TriangleMesh::read_stl_file(path, true) else { return "load-error".into() };
        mesh.its().clone()
    };
    obj.add_volume(mesh, ModelVolumeType::ModelPart).name = "block".into();
    if flags & 512 != 0 {
        obj.volumes[0].mmu_segmentation_facets.set_triangle_from_string(4, "841");
    }
    if connector >= 0 {
        let c = obj.add_volume(orca_mesh::its_make_cube(1., 1., 1.), ModelVolumeType::NegativeVolume);
        c.name = "joint".into();
        c.cut_info =
            Some(orca_model::CutInfo { connector_type: connector, radius_tolerance: 0.15, height_tolerance: 0.1 });
        c.transform.set_scaling_factor([2., 2., 4.]);
        c.transform.set_offset([x / 2., y / 2., h]);
    }
    let side = |i: u32| CutSide {
        keep: flags & (1u32 << i) != 0,
        flip: flags & (8u32 << i) != 0,
        place: flags & (32u32 << i) != 0,
    };
    let plane = assemble_transform([0., 0., h], [angle, 0., 0.], [1.; 3], [1.; 3]);
    let cut = Cut {
        instance: 0,
        plane,
        upper: side(0),
        lower: side(1),
        as_parts: flags & 4 != 0,
        keep_paint: flags & 512 != 0,
        create_dowels: flags & 128 != 0,
        connector_start: (connector >= 0).then_some(1),
    };
    let objects = if flags & 2048 != 0 {
        let mut split = cut;
        split.as_parts = true;
        split.keep_paint = false;
        let preview = split.perform_with_plane(&obj, |_, _| true).unwrap().remove(0);
        let selected: Vec<_> = preview.volumes.iter().map(|v| !v.from_upper).collect();
        cut.perform_by_contour(&obj, &preview, &selected, |_, _| true)
    } else if grooves == 0. {
        cut.perform_with_plane(&obj, |_, _| true)
    } else {
        let groove = orca_edit::Groove {
            depth: depth as f32,
            width: width as f32,
            flap_angle: flap as f32,
            angle: taper as f32,
            depth_tolerance: 0.1,
            width_tolerance: 0.1,
            count: grooves as usize,
            gap: 2.,
            radius: 30.,
        };
        cut.perform_with_groove(&obj, groove, |_, _| true)
    }
    .unwrap();
    let mut out = String::new();
    for object in objects {
        out.push_str("object ");
        matrix(&mut out, object.instances[0].transform);
        for v in object.volumes {
            write!(out, "{} {} {} ", v.name, v.kind as i32, u8::from(v.from_upper)).unwrap();
            matrix(&mut out, v.transform);
            write!(out, "{} {} ", v.mesh.vertices().len(), v.mesh.indices().len()).unwrap();
            for x in v.mesh.vertices().iter().flatten() {
                write!(out, "{:x} ", x.to_bits()).unwrap();
            }
            for i in v.mesh.indices().iter().flatten() {
                write!(out, "{i} ").unwrap();
            }
            if flags & 512 != 0 {
                for i in 0..v.mesh.indices().len() {
                    write!(out, "{}/", v.mmu_segmentation_facets.get_triangle_as_string(i)).unwrap();
                }
            }
        }
    }
    out.push_str("end");
    out
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}

#[test]
#[cfg_attr(
    not(all(target_os = "linux", target_env = "gnu")),
    ignore = "recorded with the math library of Linux; oracle/platforms/native.py compares with the official release"
)]
fn reference_cuts() {
    let input = include_str!("../../../oracle/edit/cut.txt");
    let expected = include_str!("../../../oracle/edit/expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
