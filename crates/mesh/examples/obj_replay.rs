use orca_mesh::{
    TriangleMesh,
    obj::{ObjInfo, load_obj},
};
use std::{
    fmt::Write,
    io::{self, BufRead},
};
fn describe((mesh, info): (TriangleMesh, ObjInfo)) -> String {
    let mut line = String::new();
    fn bits(s: &mut String, nums: impl IntoIterator<Item = f32>) {
        for x in nums {
            write!(s, "{:x} ", x.to_bits()).unwrap()
        }
    }
    bits(&mut line, mesh.its().vertices().iter().flatten().copied());
    for i in mesh.its().indices().iter().flatten() {
        write!(line, "{i} ").unwrap()
    }
    bits(
        &mut line,
        info.vertex_colors
            .into_iter()
            .chain(info.face_colors)
            .flatten(),
    );
    bits(&mut line, info.uvs.into_iter().flatten().flatten());
    write!(
        line,
        "{} {} ",
        u8::from(info.is_single_mtl),
        info.lost_material_name
    )
    .unwrap();
    for s in info.usemtls {
        write!(
            line,
            "{} {} {} {} {} ",
            s.name, s.face_start, s.face_end, s.vertex_first, s.vertex_end
        )
        .unwrap()
    }
    for name in info.material_order {
        let m = &info.materials[&name];
        write!(line, "{} {} ", name, m.map_kd).unwrap();
        bits(
            &mut line,
            [m.ka, m.kd, m.ke, m.ks, m.tf].into_iter().flatten(),
        );
        bits(&mut line, [m.ns, m.ni, m.d, m.illum, m.tr])
    }
    for (k, v) in info.uv_map_pngs {
        write!(line, "{k} {v} ").unwrap()
    }
    line.push_str("end");
    line
}
fn main() -> io::Result<()> {
    for row in io::stdin().lock().lines() {
        println!(
            "{}",
            load_obj(row?)
                .map(describe)
                .unwrap_or_else(|_| "error".into())
        )
    }
    Ok(())
}
#[test]
fn reference_materials() {
    let data = orca_mesh::obj::parse_obj(include_str!("../../../oracle/mesh/model1.obj"), |name| {
        assert_eq!(name, "test.mtl");
        Ok(Some(include_str!("../../../oracle/mesh/test.mtl").into()))
    })
    .unwrap();
    assert_eq!(
        describe(data),
        include_str!("../../../oracle/mesh/obj.txt").trim()
    );
}
