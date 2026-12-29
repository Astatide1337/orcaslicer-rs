use orca_edit::texture::*;
use orca_model::{Model, ModelVolumeType};
use std::fmt::Write;
fn replay(line: &str) -> String {
    let mut it = line.split_whitespace();
    let [
        x,
        y,
        z,
        max_edge,
        depth_mm,
        tile_mm,
        rotation_deg,
        midlevel,
        mask,
        tile,
        blend,
        smooth_strength,
        passes,
        projection,
        edge_smoothing,
    ] = std::array::from_fn(|_| it.next().unwrap().parse::<f32>().unwrap());
    let color = projection >= 10.;
    let projection = projection as usize % 10;
    let mask = mask as usize;
    let hex = it.next().unwrap();
    let path = it.next().unwrap();
    let png: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let mesh = if path == "-" {
        orca_mesh::its_make_cube(x.into(), y.into(), z.into())
    } else {
        let Ok(m) = orca_mesh::TriangleMesh::read_stl_file(path, true) else { return "load-error".into() };
        m.its().clone()
    };
    let mesh = subdivide_uniform(&mesh, max_edge, 2, |_, _| true).unwrap();
    let mut model = Model::default();
    let v = model.add_object().add_shared_volume(mesh.into(), ModelVolumeType::ModelPart);
    let layers = [0, 1].map(|slot| {
        for i in 0..v.mesh.indices().len() {
            if mask & (1 << ((i + slot) % 12)) != 0 {
                assert!(v.texture_displacement_facets[slot].set_triangle_from_string(i, "4"));
            }
        }
        Layer {
            adjustments: Default::default(),
            color_enabled: color,
            slot,
            edge_smoothing,
            projection: match projection {
                5 => Projection::ModelUv,
                0 => Projection::Triplanar,
                1 => Projection::Cylindrical,
                2 => Projection::Spherical,
                4 => Projection::View { right: [1., 0., 0.], up: [0., 1., 0.] },
                _ => panic!(),
            },
            png: &png,
            depth_mm,
            tile_mm,
            rotation_deg,
            offset: [0.; 2],
            midlevel,
            invert: slot == 1,
            tile: [Tile::Off, Tile::Repeat, Tile::Mirror][tile as usize],
            blend: [Blend::Add, Blend::Subtract, Blend::Multiply, Blend::Divide, Blend::Override][blend as usize],
        }
    });
    let uv: Vec<_> =
        (0..3 * v.mesh.indices().len()).map(|i| [(i % 11) as f32 / 10., (i * 3 % 17) as f32 / 16.]).collect();
    let Bake { mesh, colors } = bake(
        v,
        &layers,
        Options {
            displace_border: mask & 1 != 0,
            smooth_strength,
            smooth_iterations: passes as usize,
            ..Default::default()
        },
        Some(&uv),
        |[r, g, b]| Some(((r + 2. * g + 3. * b) * 5.) as u8),
        |_| true,
    )
    .unwrap();
    let mut out = format!("{:x} {:x}", mesh.vertices().len(), mesh.indices().len());
    for v in mesh.vertices().iter().flatten() {
        write!(out, " {:x}", v.to_bits()).unwrap()
    }
    for f in mesh.indices().iter().flatten() {
        write!(out, " {f:x}").unwrap()
    }
    if color {
        for c in colors {
            write!(out, " {c:x}").unwrap();
        }
    }
    out
}
fn main() {
    for line in std::io::stdin().lines() {
        println!("{}", replay(&line.unwrap()));
    }
}
#[test]
fn reference_texture() {
    let input = include_str!("../../../oracle/edit/texture.txt");
    let expected = include_str!("../../../oracle/edit/texture_expected.txt");
    assert_eq!(input.lines().count(), expected.lines().count());
    for (line, answer) in input.lines().zip(expected.lines()) {
        assert_eq!(replay(line), answer, "{line}");
    }
}
